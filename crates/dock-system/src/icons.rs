//! The icons of apps, as Windows draws them.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    env::current_exe,
    ffi::c_void,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    mem::size_of,
    process::{Child, Command, Stdio},
    slice,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HMODULE, SIZE},
        Graphics::Gdi::*,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
            LibraryLoader::*,
            Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL},
        },
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HRESULT, HSTRING, Owned, PCWSTR, Result, w},
};

use crate::{gpu::Pixels, log};

#[derive(Clone, Debug)]
pub struct Icon {
    /// Exactly as large as it is shown at rest.
    pub exact: Pixels,
    /// For every larger size, if it was asked for.
    pub large: Option<Pixels>,
}

/// After an icon, at least, so that the processor stays free for the glass.
const PAUSE: Duration = Duration::from_millis(5);
/// Between two icons nobody has asked for yet: all of Start takes half a minute.
const CALM: Duration = Duration::from_millis(120);
/// The helper ends once nobody has asked for anything for so long.
const REST: Duration = Duration::from_secs(10);
/// The first argument of the program when it is to load icons for the dock.
pub const HELPER: &str = "--icons";
/// How much larger `Icon::large` is.
const LARGER: u32 = 3;

/// The address of something in the shell, as Windows itself writes it: found at once, where a
/// name takes ten milliseconds.
pub type Place = [u8];

/// The place of an item. Empty if Windows does not tell.
pub fn place_of(item: &IShellItem) -> Arc<Place> {
    // SAFETY: The list is copied as far as Windows says it goes, then freed.
    unsafe {
        let Ok(list) = SHGetIDListFromObject(item) else { return Arc::default() };
        let place = Arc::from(slice::from_raw_parts(list.cast::<u8>(), ILGetSize(Some(list)) as usize));
        CoTaskMemFree(Some(list.cast()));
        place
    }
}

/// What icon to load.
pub struct Order {
    /// Comes back with the icon.
    pub name: u64,
    pub place: Option<Arc<Place>>,
    /// Files, or apps as `shell:AppsFolder\` and an id, or a file, a comma and the number of an
    /// icon in it. The first that has an icon counts.
    pub open: Vec<String>,
    /// How many pixels wide it is.
    pub exact: u32,
    /// Whether it is shown larger too: Windows keeps a quarter of a megabyte for each of those.
    pub grows: bool,
}

impl Order {
    /// May take a tenth of a second. The calling thread needs COM.
    fn load(&self) -> Option<Icon> {
        self.open.iter().find_map(|open| {
            let part = resource(open).and_then(|(file, n)| load_part(file, n, self.exact, self.grows));
            part.or_else(|| load(&find(self.place.as_deref(), open).ok()?, self.exact, self.grows, is_program(open)))
        })
    }
}

/// The item at `place`, or else the one called `open`.
fn find(place: Option<&Place>, open: &str) -> Result<IShellItemImageFactory> {
    // SAFETY: Plain calls; a list of items ends with two zeros, which is checked.
    unsafe {
        place
            .filter(|place| place.ends_with(&[0, 0]))
            .and_then(|place| SHCreateItemFromIDList(place.as_ptr().cast()).ok())
            .map_or_else(|| SHCreateItemFromParsingName(&HSTRING::from(open), None), Ok)
    }
}

/// The file and the number in "file,number".
fn resource(open: &str) -> Option<(&str, i32)> {
    let (file, n) = open.rsplit_once(',')?;
    Some((file.trim_matches('"'), n.trim().parse().ok()?))
}

/// One of the icons in a file.
fn load_part(file: &str, n: i32, side: u32, grows: bool) -> Option<Icon> {
    let file = HSTRING::from(file);
    let one = |side: u32| {
        let mut icon = HICON::default();
        // SAFETY: Reads the file without running any of it; the icon is freed.
        let icon: Owned<HICON> = unsafe {
            SHDefExtractIconW(&file, n, 0, Some(&mut icon), None, side).ok().ok()?;
            Owned::new(icon)
        };
        if icon.is_invalid() { None } else { from_handle(icon.0 as u32).map(|pixels| pixels.within(side)) }
    };
    Some(Icon { exact: one(side)?, large: if grows { one(side * LARGER) } else { None } })
}

fn load(item: &IShellItemImageFactory, side: u32, grows: bool, program: bool) -> Option<Icon> {
    let image = |side| image(item, side, program).ok();
    let exact = image(side)?;
    let large = grows.then(|| {
        // An app without a large icon has the small one in the middle of nothing.
        let sizes = [side * LARGER, 48].into_iter();
        let mut large = sizes.filter_map(image).filter(|p| filled(p) >= 0.7 * filled(&exact));
        large.next().unwrap_or_else(|| exact.clone())
    });
    Some(Icon { exact, large })
}

/// Windows has no answer yet.
const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);

/// Now and then Windows says that it is still at it, and to ask again.
fn patient<T>(ask: impl Fn() -> Result<T>) -> Result<T> {
    const TIMES: usize = 10;
    for _ in 1..TIMES {
        match ask() {
            Err(e) if e.code() == E_PENDING => thread::sleep(Duration::from_millis(20)),
            answer => return answer,
        }
    }
    ask()
}

/// Whether this is called like something that has an icon of its own.
fn is_program(open: &str) -> bool {
    let open = open.to_lowercase();
    open.starts_with("shell:appsfolder\\") || open.ends_with(".exe") || open.ends_with(".lnk")
}

/// The icon of an item in this size. While much is asked of Windows, it now and then has the white
/// page for a program, and the right icon a moment later.
fn image(item: &IShellItemImageFactory, side: u32, program: bool) -> Result<Pixels> {
    let size = SIZE { cx: side as i32, cy: side as i32 };
    let ask = || {
        // SAFETY: `Owned` frees the bitmap.
        let bitmap: Owned<HBITMAP> = unsafe { item.GetImage(size, SIIGBF_ICONONLY).map(|it| Owned::new(it)) }?;
        let mut pixels = rows(*bitmap);
        multiply(&mut pixels.bgra);
        Ok(pixels)
    };
    if !program {
        return patient(ask);
    }
    let own = patient(|| ask().and_then(|icon| if is_page(&icon) { Err(E_PENDING.into()) } else { Ok(icon) }));
    // The page is better than nothing.
    own.or_else(|_| patient(ask))
}

/// Whether this is the white page Windows shows for a file no program is for.
fn is_page(icon: &Pixels) -> bool {
    /// By its side.
    static PAGES: Mutex<Vec<(u32, u64)>> = Mutex::new(vec![]);
    let print = |icon: &Pixels| {
        let mut hasher = DefaultHasher::new();
        icon.bgra.hash(&mut hasher);
        hasher.finish()
    };
    let load = |side| {
        // SAFETY: Plain calls; the list is freed. The file need not be there.
        let item: IShellItemImageFactory = unsafe {
            let list = SHSimpleIDListFromPath(w!("C:\\page.of no kind"));
            let item = SHCreateItemFromIDList(list);
            CoTaskMemFree(Some(list.cast()));
            item.ok()?
        };
        image(&item, side, false).ok()
    };
    let mut pages = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
    let known = pages.iter().find(|(side, _)| *side == icon.width).map(|(_, page)| *page);
    let page = known.or_else(|| {
        let [page, again] = [print(&load(icon.width)?), print(&load(icon.width)?)];
        // Kept for good, so not what Windows only says while it is busy.
        if page == again {
            pages.push((icon.width, page));
        }
        Some(again)
    });
    page == Some(print(icon))
}

/// Loads the wide icons of Start in a program of its own: only its end gives back what Windows
/// keeps of them. It ends with this, and with the dock.
struct Helper(Child);

impl Helper {
    fn new() -> io::Result<Self> {
        Command::new(current_exe()?).arg(HELPER).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map(Self)
    }

    fn load(&mut self, order: &Order) -> io::Result<Option<Icon>> {
        let (Some(ask), Some(answer)) = (&mut self.0.stdin, &mut self.0.stdout) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        send(ask, order)?;
        receive(answer)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The whole life of the helper.
pub fn help() -> io::Result<()> {
    // SAFETY: Called before the first window.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    make_list();
    begin();
    answer(&mut io::stdin().lock(), &mut io::stdout().lock())
}

/// An icon for every order, until there are no more.
fn answer(asked: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut exact = [0; 4];
    while asked.read_exact(&mut exact).is_ok() {
        let place = Some(Arc::from(get(asked)?));
        let open = String::from_utf8_lossy(&get(asked)?).split('\0').map(String::from).collect();
        let order = Order { name: 0, place, open, exact: u32::from_le_bytes(exact), grows: false };
        let Pixels { width, height, bgra } =
            order.load().map_or(Pixels { width: 0, height: 0, bgra: vec![] }, |icon| icon.exact);
        to.write_all([width, height].map(u32::to_le_bytes).as_flattened())?;
        put(to, &bgra)?;
        to.flush()?;
    }
    Ok(())
}

fn send(to: &mut impl Write, order: &Order) -> io::Result<()> {
    to.write_all(&order.exact.to_le_bytes())?;
    put(to, order.place.as_deref().unwrap_or_default())?;
    put(to, order.open.join("\0").as_bytes())
}

fn receive(from: &mut impl Read) -> io::Result<Option<Icon>> {
    let mut size = [[0; 4]; 2];
    from.read_exact(size.as_flattened_mut())?;
    let ([width, height], bgra) = (size.map(u32::from_le_bytes), get(from)?);
    if bgra.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((width > 0).then_some(Icon { exact: Pixels { width, height, bgra }, large: None }))
}

/// Some bytes, after how many they are.
fn put(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    to.write_all(&(bytes.len() as u32).to_le_bytes())?;
    to.write_all(bytes)
}

fn get(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut count = [0; 4];
    from.read_exact(&mut count)?;
    let mut bytes = vec![0; u32::from_le_bytes(count) as usize];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The widest icon that costs next to nothing: 48 pixels at 100 %. Of a wider one Windows keeps the
/// picture of 256 pixels, a quarter of a megabyte, for as long as the program runs.
fn small() -> u32 {
    // SAFETY: A plain call.
    48 * unsafe { GetDpiForSystem() } / 96
}

/// Loads with the helper what is wide. Whatever is wrong with it, the icon comes.
fn load_aside(helper: &mut Option<Helper>, order: &Order) -> Option<Icon> {
    if order.grows || order.exact <= small() {
        return order.load();
    }
    let mut ask = || -> io::Result<Option<Icon>> {
        if helper.is_none() {
            *helper = Some(Helper::new()?);
        }
        helper.as_mut().map_or(Ok(None), |helper| helper.load(order))
    };
    ask().unwrap_or_else(|e| {
        log!("icons: the helper failed: {e}");
        *helper = None;
        order.load()
    })
}

/// The picture behind an icon's handle, also one of another program. `None` if it is gone or
/// has no colours.
pub fn from_handle(icon: u32) -> Option<Pixels> {
    let mut about = ICONINFO::default();
    // Handles of windows and icons are numbers of 32 bits, and are made longer like this.
    let icon = HICON(icon as i32 as isize as *mut c_void);
    // SAFETY: Fails if the icon is gone; both bitmaps are this program's own and freed.
    let (colour, mask) = unsafe {
        GetIconInfo(icon, &mut about).ok()?;
        (Owned::new(about.hbmColor), Owned::new(about.hbmMask))
    };
    let mut pixels = Some(*colour).filter(|colour| !colour.is_invalid()).map(rows)?;
    if pixels.bgra.is_empty() {
        return None;
    }
    let points = pixels.bgra.as_chunks_mut::<4>().0;
    // Old ones say in a second picture what is empty: white.
    if points.iter().all(|p| p[3] == 0) {
        for (p, hole) in points.iter_mut().zip(rows(*mask).bgra.as_chunks::<4>().0) {
            *p = if hole[0] == 0 { [p[0], p[1], p[2], 255] } else { [0; 4] };
        }
    }
    multiply(&mut pixels.bgra);
    Some(pixels)
}

/// Where an icon was loaded from: a file, and the number or the name it has in there.
#[derive(PartialEq, Eq, Hash)]
struct Source {
    file: Vec<u16>,
    id: u16,
    name: Vec<u16>,
}

impl Source {
    /// `None` for one that was drawn, or lies on another computer.
    fn of(icon: u32) -> Option<Self> {
        let mut about = ICONINFOEXW { cbSize: size_of::<ICONINFOEXW>() as u32, ..Default::default() };
        // SAFETY: The structure carries its size; both bitmaps are freed.
        unsafe {
            GetIconInfoExW(HICON(icon as i32 as isize as *mut c_void), &mut about).ok().ok()?;
            drop((Owned::new(about.hbmColor), Owned::new(about.hbmMask)));
        }
        let text = |all: &[u16]| all.iter().copied().take_while(|unit| *unit != 0).chain([0]).collect::<Vec<_>>();
        let source = Self { file: text(&about.szModName), id: about.wResID, name: text(&about.szResName) };
        let there = |file: &[u16]| file.len() > 3 && file[1] == u16::from(b':');
        (there(&source.file) && (source.id != 0 || source.name.len() > 1)).then_some(source)
    }

    /// At least as large as asked for, if it is there.
    fn load(&self, side: u32) -> Option<Pixels> {
        let which = if self.id != 0 { PCWSTR(usize::from(self.id) as *const u16) } else { PCWSTR(self.name.as_ptr()) };
        // SAFETY: Reads the file without running any of it. Both texts end with a zero, and the
        // list is as long as Windows says and used while the file is open.
        unsafe {
            let how = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
            let file: Owned<HMODULE> = Owned::new(LoadLibraryExW(PCWSTR(self.file.as_ptr()), None, how).ok()?);
            let list = FindResourceW(Some(*file), which, RT_GROUP_ICON);
            let size = SizeofResource(Some(*file), list) as usize;
            let list = LockResource(LoadResource(Some(*file), list).ok()?).cast::<u8>();
            let best = if list.is_null() { None } else { best_side(slice::from_raw_parts(list, size), side) }? as i32;
            let icon = LoadImageW(Some((*file).into()), which, IMAGE_ICON, best, best, Default::default()).ok()?;
            let icon: Owned<HICON> = Owned::new(HICON(icon.0));
            from_handle(icon.0 as u32).map(|pixels| pixels.within(side))
        }
    }
}

/// Which of the sizes of one icon serves best for this one: the next larger, or else the largest.
/// `list` is how a program has them: six bytes, then fourteen for each.
fn best_side(list: &[u8], side: u32) -> Option<u32> {
    let sides = || {
        list.get(6..).into_iter().flat_map(|all| all.as_chunks::<14>().0).map(|one| match one[0] {
            0 => 256,
            wide => u32::from(wide),
        })
    };
    sides().filter(|wide| *wide >= side).min().or_else(|| sides().max())
}

/// The pictures of small icons for places of one size.
#[derive(Default)]
pub struct Small {
    side: u32,
    /// Those that came out of files.
    known: HashMap<Source, Option<Pixels>>,
}

impl Small {
    /// The picture behind an icon's handle, exactly as large as its place. A handle holds one
    /// size only, so this looks into the file it came from; one that was drawn is made smaller,
    /// but never larger. `None` if it is gone.
    pub fn picture(&mut self, icon: u32, side: u32) -> Option<Pixels> {
        const MOST: usize = 64;
        if self.side != side || self.known.len() > MOST {
            (self.side, self.known) = (side, HashMap::new());
        }
        let known = Source::of(icon)
            .and_then(|source| self.known.entry(source).or_insert_with_key(|source| source.load(side)).clone());
        known.or_else(|| Some(from_handle(icon)?.within(side)))
    }
}

/// The icon of this program. 0 if it has none, as a test.
pub fn own() -> u32 {
    // SAFETY: Windows keeps one that is shared, and frees it at the end of the program.
    let icon = unsafe {
        GetModuleHandleW(None)
            .and_then(|own| LoadImageW(Some(own.into()), PCWSTR(1 as _), IMAGE_ICON, 32, 32, LR_SHARED))
    };
    icon.map_or(0, |icon| icon.0 as usize as u32)
}

/// What a bitmap holds, from its top.
fn rows(bitmap: HBITMAP) -> Pixels {
    let mut about = BITMAP::default();
    // SAFETY: `about` has the size given; a bitmap that is none leaves it at zero.
    unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) };
    let (width, height) = (about.bmWidth, about.bmHeight.abs());
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bgra = vec![0; (width * height * 4) as usize];
    let into = Some(bgra.as_mut_ptr().cast());
    // SAFETY: `bgra` holds all of the rows.
    unsafe {
        let screen = GetDC(None);
        GetDIBits(screen, bitmap, 0, height as u32, into, &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
    }
    Pixels { width: width as u32, height: height as u32, bgra }
}

/// Some icons come without alpha, some with colours not yet multiplied by it.
fn multiply(bgra: &mut [u8]) {
    let points = bgra.as_chunks_mut::<4>().0;
    if points.iter().all(|p| p[3] == 0) {
        points.iter_mut().for_each(|p| p[3] = 255);
    } else if points.iter().any(|p| p[..3].iter().any(|colour| *colour > p[3])) {
        for p in points {
            let a = u16::from(p[3]);
            p[..3].iter_mut().for_each(|colour| *colour = ((u16::from(*colour) * a + 127) / 255) as u8);
        }
    }
}

/// How much of the frame's side the picture takes up.
fn filled(p: &Pixels) -> f32 {
    let (w, h) = (p.width as usize, p.height as usize);
    let seen = || p.bgra.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 16).map(|(i, _)| (i % w, i / w));
    // Windows draws a thin line around some of the frames. Nothing follows right behind it.
    let to_edge = |x: usize, y: usize| x.min(y).min(w - 1 - x).min(h - 1 - y);
    let line = !seen().any(|(x, y)| (2..4).contains(&to_edge(x, y)));
    let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
    for (x, y) in seen().filter(|(x, y)| !line || to_edge(*x, *y) >= 2) {
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
    }
    r.saturating_sub(l).max(b.saturating_sub(t)) as f32 / w.max(h).max(1) as f32
}

enum Ask {
    Now(Order),
    /// Everything that may be wanted some day.
    Ahead(Vec<Order>),
}

/// Gives out what is wanted, and in between gets ready what may be wanted. Calls `rest` once there
/// was nothing to do for a while.
fn serve(
    asked: &Receiver<Ask>,
    (calm, long): (Duration, Duration),
    load: impl Fn(&Order) -> Option<Icon>,
    on: impl Fn(u64, Option<Icon>),
    rest: impl Fn(),
) {
    let mut rests = true;
    let mut ahead: VecDeque<Order> = VecDeque::new();
    let mut ready: HashMap<u64, Option<Icon>> = HashMap::new();
    loop {
        // Whoever waits for an icon does not wait for these.
        let ask = match (ahead.is_empty(), rests) {
            (false, _) => asked.recv_timeout(calm),
            (true, false) => asked.recv_timeout(long),
            (true, true) => asked.recv().map_err(Into::into),
        };
        rests = false;
        match ask {
            Ok(Ask::Now(order)) => {
                if let Some(icon) = ready.get(&order.name) {
                    on(order.name, icon.clone());
                    continue;
                }
                let icon = load(&order);
                // Only what is on the list stays.
                if let Some(at) = ahead.iter().position(|known| known.name == order.name && !order.grows) {
                    ahead.remove(at);
                    ready.insert(order.name, icon.clone());
                }
                on(order.name, icon);
            }
            Ok(Ask::Ahead(orders)) => {
                ready.retain(|name, _| orders.iter().any(|order| order.name == *name));
                ahead = orders.into();
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(order) = ahead.pop_front() {
                    ready.insert(order.name, load(&order));
                } else {
                    rest();
                    rests = true;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Windows makes its list of icons when the first one is asked for. If two threads do so at once,
/// that one is a white sheet for as long as the program runs.
fn make_list() {
    // SAFETY: `about` has the size given.
    unsafe {
        let mut about = SHFILEINFOW::default();
        let flags = SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES;
        SHGetFileInfoW(w!(".txt"), Default::default(), Some(&mut about), size_of::<SHFILEINFOW>() as u32, flags);
    }
}

/// Gets the calling thread ready to load icons, for its whole life.
fn begin() {
    // SAFETY: Both concern only this thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Loads icons on a thread of its own.
pub struct IconLoader(Sender<Ask>);

impl IconLoader {
    /// `on` hears, on that thread, the name given to `want` and the icon.
    pub fn new(on: impl Fn(u64, Option<Icon>) + Send + 'static) -> io::Result<Self> {
        make_list();
        let (wanted, orders) = channel();
        thread::Builder::new().name("icons".into()).spawn(move || {
            begin();
            let helper = RefCell::new(None);
            let load = |order: &Order| {
                let began = Instant::now();
                let icon = load_aside(&mut helper.borrow_mut(), order);
                if !order.grows {
                    thread::sleep(began.elapsed().max(PAUSE));
                }
                icon
            };
            serve(&orders, (CALM, REST), load, on, || drop(helper.take()));
        })?;
        Ok(Self(wanted))
    }

    pub fn want(&self, order: Order) {
        // Fails only while the program ends.
        let _ = self.0.send(Ask::Now(order));
    }

    /// Loads these when there is nothing else to do, and keeps them: `want` then has them at
    /// once. Takes the place of an earlier list.
    pub fn get_ready(&self, orders: Vec<Order>) {
        let _ = self.0.send(Ask::Ahead(orders));
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::E_FAIL;

    use super::*;

    /// A white square of `size` in the middle of a clear frame.
    fn framed(side: u32, size: u32) -> Pixels {
        let gap = (side - size) / 2;
        let on = |v: u32| v >= gap && v < gap + size;
        let bgra = (0..side * side).flat_map(|i| if on(i % side) && on(i / side) { [255; 4] } else { [0; 4] });
        Pixels { width: side, height: side, bgra: bgra.collect() }
    }

    #[test]
    fn a_picture_fills_its_frame_apart_from_a_thin_line_around_it() {
        assert_eq!([(30, 28), (256, 32), (40, 40)].map(|(side, size)| filled(&framed(side, size)).to_bits()), {
            [28.0 / 30.0, 0.125, 1.0f32].map(f32::to_bits)
        });
        let mut lined = framed(120, 48);
        for i in 0..120 {
            for at in [i, 119 * 120 + i, i * 120, i * 120 + 119] {
                lined.bgra[at * 4 + 3] = 90;
            }
        }
        assert_eq!(filled(&lined), 0.4);
        assert_eq!(filled(&Pixels { width: 0, height: 0, bgra: vec![] }), 0.0);
    }

    #[test]
    fn colours_end_up_multiplied_once() {
        for (from, to) in [([200, 100, 0, 128], [100, 50, 0, 128]), ([100, 50, 0, 128], [100, 50, 0, 128])] {
            let mut bgra = from;
            multiply(&mut bgra);
            assert_eq!(bgra, to);
        }
        let mut old = [9, 8, 7, 0];
        multiply(&mut old);
        assert_eq!(old, [9, 8, 7, 255]);
    }

    #[test]
    fn a_small_icon_is_as_large_as_its_place() {
        // SAFETY: Icons of this test only, and a file of Windows that is only read.
        unsafe {
            let file = LoadLibraryW(w!("shell32.dll")).unwrap();
            let named = |id: usize| PCWSTR(id as *const u16);
            let there = |id: &usize| !FindResourceW(Some(file), named(*id), RT_GROUP_ICON).is_invalid();
            let first = named((1..999).find(there).unwrap());
            let icon = LoadImageW(Some(file.into()), first, IMAGE_ICON, 16, 16, Default::default()).unwrap();
            let handle = icon.0 as u32;
            assert_eq!(from_handle(handle).unwrap().width, 16);
            let mut small = Small::default();
            for side in [16, 20, 40] {
                let picture = small.picture(handle, side).unwrap();
                assert_eq!((picture.width, picture.height), (side, side));
                assert_eq!(small.known.len(), 1, "it came out of the file");
            }
            // One that was drawn has nothing but itself.
            for (is, place, shown) in [(32, 20, 20), (16, 20, 16)] {
                let (colours, mask) = (vec![255u8; is * is * 4], vec![0u8; is * is / 8]);
                let drawn = CreateIcon(None, is as i32, is as i32, 1, 32, mask.as_ptr(), colours.as_ptr()).unwrap();
                assert_eq!(small.picture(drawn.0 as u32, place).unwrap().width, shown);
                DestroyIcon(drawn).unwrap();
            }
            DestroyIcon(HICON(icon.0)).unwrap();
        }
        assert!(Small::default().picture(0, 20).is_none());
    }

    #[test]
    fn the_next_larger_size_serves_best() {
        let list = |sides: &[u8]| {
            let one = |side: &u8| [&[*side, *side][..], &[0; 12]].concat();
            [vec![0; 6], sides.iter().flat_map(one).collect()].concat()
        };
        let best = |sides: &[u8], side| best_side(&list(sides), side);
        assert_eq!([20, 24, 40, 64].map(|side| best(&[16, 0, 48, 24, 32], side)), [24, 24, 48, 256].map(Some));
        assert_eq!((best(&[16], 20), best(&[], 20), best_side(&[1, 2], 20)), (Some(16), None, None));
    }

    fn order(name: u64) -> Order {
        Order { name, place: None, open: vec![], exact: 36, grows: false }
    }

    fn ahead(names: &[u64]) -> Ask {
        Ask::Ahead(names.iter().copied().map(order).collect())
    }

    /// Serves until `last` icons were loaded, with `then` asked for when that many were.
    /// Returns what was loaded and what was given out.
    fn serving(first: Vec<Ask>, last: usize, then: impl Fn(usize) -> Vec<Ask>) -> (Vec<u64>, Vec<u64>) {
        let (ask, asked) = channel();
        first.into_iter().for_each(|a| ask.send(a).unwrap());
        let ask = RefCell::new(Some(ask));
        let (loaded, given) = (RefCell::new(vec![]), RefCell::new(vec![]));
        let load = |order: &Order| {
            loaded.borrow_mut().push(order.name);
            let count = loaded.borrow().len();
            then(count).into_iter().for_each(|a| ask.borrow().as_ref().unwrap().send(a).unwrap());
            if count == last {
                ask.take();
            }
            None
        };
        serve(&asked, (Duration::ZERO, REST), load, |name, _| given.borrow_mut().push(name), || ());
        (loaded.into_inner(), given.into_inner())
    }

    #[test]
    fn what_is_wanted_goes_before_what_may_be() {
        let first = vec![ahead(&[1, 2, 3]), Ask::Now(order(3)), Ask::Now(order(9))];
        // The others wait until somebody wants them.
        assert_eq!(serving(first, 4, |_| vec![]), (vec![3, 9, 1, 2], vec![3, 9]));
    }

    #[test]
    fn what_is_ready_comes_at_once() {
        let then = |count| if count == 2 { [2, 1, 1].map(|name| Ask::Now(order(name))).into() } else { vec![] };
        assert_eq!(serving(vec![ahead(&[1, 2, 4])], 3, then), (vec![1, 2, 4], vec![2, 1, 1]));
    }

    #[test]
    fn a_newer_list_loads_everything_again() {
        // Setting up a program may have changed its icon.
        let then = |count| if count == 2 { vec![ahead(&[2, 3]), Ask::Now(order(2))] } else { vec![] };
        assert_eq!(serving(vec![ahead(&[1, 2])], 4, then), (vec![1, 2, 2, 3], vec![2]));
    }

    #[test]
    fn after_a_while_without_work_it_rests_once() {
        let (ask, asked) = channel();
        ask.send(ahead(&[1])).unwrap();
        ask.send(Ask::Now(order(2))).unwrap();
        let (ask, done) = (RefCell::new(Some(ask)), RefCell::new(vec![]));
        let rest = || {
            done.borrow_mut().push(0);
            // Once more after new work, then it ends.
            let last = done.borrow().len() > 3;
            let ask = if last { ask.take() } else { ask.borrow().clone() };
            ask.unwrap().send(Ask::Now(order(3))).unwrap();
        };
        let load = |order: &Order| {
            done.borrow_mut().push(order.name);
            None
        };
        serve(&asked, (Duration::ZERO, Duration::from_millis(1)), load, |_, _| (), rest);
        assert_eq!(done.into_inner(), [2, 1, 0, 3, 0, 3]);
    }

    #[test]
    fn a_program_is_not_shown_as_the_white_page() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(is_program("shell:AppsFolder\\some.app") && is_program("C:\\A.EXE") && !is_program("C:\\a.txt"));
        // A file of no kind has it.
        let file = std::env::temp_dir().join(format!("dock-{}.of no kind", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let item = find(None, file.to_str().unwrap()).unwrap();
        // Windows may be busy while it draws this one, too. What it is compared with must be right.
        assert!((0..3).any(|_| is_page(&image(&item, 70, false).unwrap())));
        std::fs::remove_file(&file).unwrap();
        let explorer = find(None, "C:\\Windows\\explorer.exe").unwrap();
        assert!((0..50).all(|_| !is_page(&image(&explorer, 70, true).unwrap())));
    }

    #[test]
    fn the_helper_sends_the_same_icons() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let explorer = "C:\\Windows\\explorer.exe";
        // SAFETY: A plain call with a text that outlives it.
        let place = place_of(&unsafe { SHCreateItemFromParsingName(&HSTRING::from(explorer), None) }.unwrap());
        let order = |place, open: &[&str]| Order {
            name: 0,
            place,
            open: open.iter().map(|o| o.to_string()).collect(),
            exact: 70,
            grows: false,
        };
        let nowhere = "C:\\no\\sùch.exe";
        let orders = [order(Some(place), &[nowhere]), order(None, &[nowhere, explorer]), order(None, &[nowhere])];
        let (mut asked, mut said) = (vec![], vec![]);
        orders.iter().for_each(|order| send(&mut asked, order).unwrap());
        answer(&mut &asked[..], &mut said).unwrap();
        let (mut said, own) = (&said[..], orders[0].load().unwrap().exact);
        assert_eq!((own.width, own.height), (70, 70));
        for _ in 0..2 {
            let icon = receive(&mut said).unwrap().unwrap();
            assert!((icon.exact.width, icon.exact.height, &icon.exact.bgra) == (70, 70, &own.bgra));
        }
        assert!(receive(&mut said).unwrap().is_none());
        // It has ended, or says something else.
        assert!(receive(&mut said).is_err());
        assert!(receive(&mut &[1u8; 13][..]).is_err());
    }

    #[test]
    fn who_is_still_at_it_is_asked_again_but_not_for_ever() {
        let asked = std::cell::Cell::new(0);
        let ask = |ready: usize, last: Result<u8>| {
            asked.set(0);
            let answer = patient(|| {
                asked.set(asked.get() + 1);
                if asked.get() < ready { Err(E_PENDING.into()) } else { last.clone() }
            });
            (answer.ok(), asked.get())
        };
        assert_eq!(ask(3, Ok(7)), (Some(7), 3));
        assert_eq!(ask(1, Err(E_FAIL.into())), (None, 1));
        assert_eq!(ask(99, Ok(7)), (None, 10));
    }

    #[test]
    fn a_program_has_an_icon() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let explorer = "C:\\Windows\\explorer.exe";
        let load = |place: Option<Arc<Place>>, open: &str, grows| {
            let open = vec![open.to_string()];
            Order { name: 0, place, open, exact: 30, grows }.load().map(|icon| (icon.exact.width, icon.large))
        };
        let (exact, large) = load(None, explorer, true).unwrap();
        assert_eq!((exact, large.unwrap().width), (30, 90));
        // The place comes first, and a wrong one does no harm.
        // SAFETY: A plain call with a text that outlives it.
        let place = place_of(&unsafe { SHCreateItemFromParsingName(&HSTRING::from(explorer), None) }.unwrap());
        assert_eq!(load(Some(place), "C:\\no\\such.exe", false).unwrap().1, None);
        assert!(load(Some(Arc::default()), explorer, false).is_some());
        assert!(load(None, "C:\\no\\such.exe", true).is_none());
        // One of several in a file.
        let (exact, large) = load(None, "C:\\Windows\\explorer.exe,1", true).unwrap();
        assert_eq!((exact, large.unwrap().width), (30, 90));
        assert!(load(None, "C:\\no\\such.ico,0", true).is_none());
    }
}
