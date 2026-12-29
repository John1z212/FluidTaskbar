//! Files that are dragged onto the dock and out of it.

use std::{cell::Cell, ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt, path::PathBuf};

use windows::{
    Win32::{
        Foundation::{HWND, POINT, POINTL},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            Shell::*,
            WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo, MSG, PM_NOREMOVE, PeekMessageW},
        },
    },
    core::{Ref, Result, implement},
};

use crate::{
    files::{bundle, with_ole},
    pins::can_pin,
    toasts::class_of,
};

#[derive(Clone, Debug, PartialEq)]
pub enum DropNews {
    /// Files are over the window, at this place on the screen, or no longer; and whether they
    /// are all things that can be pinned.
    Over(Option<(i32, i32)>, bool),
    /// They were left there.
    Files(Vec<PathBuf>, (i32, i32)),
}

const PATHS: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

/// Takes files for a window until it is dropped.
pub struct DropWatch(HWND);

/// Has `news` hear about files over the window. It says whether they can be left there.
/// For the thread of the window, which must have the single threaded kind of COM.
pub fn watch_drops(hwnd: HWND, news: impl Fn(DropNews) -> bool + 'static) -> Result<DropWatch> {
    // SAFETY: The window is alive and belongs to this thread. Without the helper the
    // picture of the files is missing while they are over the window.
    unsafe {
        OleInitialize(None)?;
        let picture = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target = Target { hwnd, news: Box::new(news), picture, files: Cell::new(None) };
        RegisterDragDrop(hwnd, &IDropTarget::from(target))?;
    }
    Ok(DropWatch(hwnd))
}

impl Drop for DropWatch {
    fn drop(&mut self) {
        // SAFETY: On the thread it was made on. A window that is gone only makes it fail.
        unsafe {
            let _ = RevokeDragDrop(self.0);
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    news: Box<dyn Fn(DropNews) -> bool>,
    picture: Option<IDropTargetHelper>,
    /// Whether the files over the window can be pinned. `None`: they are no files.
    files: Cell<Option<bool>>,
}

impl Target {
    /// Says what happens if the files are let go of here: they always stay where they are.
    /// `shows` moves their picture there.
    fn answer(&self, at: &POINTL, effect: *mut DROPEFFECT, shows: impl Fn(&IDropTargetHelper, &POINT, DROPEFFECT)) {
        let takes = self.files.get().is_some_and(|pins| (self.news)(DropNews::Over(Some((at.x, at.y)), pins)));
        // SAFETY: Valid, as the caller of the target promises.
        let effect = unsafe { &mut *effect };
        let offered = |way: &DROPEFFECT| takes && effect.contains(*way);
        *effect = [DROPEFFECT_LINK, DROPEFFECT_COPY].into_iter().find(offered).unwrap_or(DROPEFFECT_NONE);
        self.picture.iter().for_each(|picture| shows(picture, &POINT { x: at.x, y: at.y }, *effect));
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?;
        // SAFETY: Only asks.
        let files = unsafe { data.QueryGetData(&PATHS) }.is_ok().then(|| paths(data));
        self.files.set(files.map(|files| !files.is_empty() && files.iter().all(|file| can_pin(file))));
        // SAFETY: A plain call, as below.
        self.answer(at, effect, |picture, at, effect| drop(unsafe { picture.DragEnter(self.hwnd, data, at, effect) }));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: As above.
        self.answer(at, effect, |picture, at, effect| drop(unsafe { picture.DragOver(at, effect) }));
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.files.set(None);
        (self.news)(DropNews::Over(None, false));
        // SAFETY: As above.
        self.picture.iter().for_each(|picture| drop(unsafe { picture.DragLeave() }));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?;
        // SAFETY: As above.
        self.answer(at, effect, |picture, at, effect| drop(unsafe { picture.Drop(data, at, effect) }));
        (self.news)(DropNews::Over(None, false));
        // SAFETY: As in `answer`.
        if self.files.take().is_some() && unsafe { *effect } != DROPEFFECT_NONE {
            (self.news)(DropNews::Files(paths(data), (at.x, at.y)));
        }
        Ok(())
    }
}

fn paths(data: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: What comes back is given back once it is read. Windows says how long each
    // path is, and writes one zero more.
    unsafe {
        let Ok(mut medium) = data.GetData(&PATHS) else { return Vec::new() };
        let list = HDROP(medium.u.hGlobal.0);
        let path = |n| {
            let mut path = vec![0; DragQueryFileW(list, n, None) as usize + 1];
            let long = DragQueryFileW(list, n, Some(&mut path)) as usize;
            PathBuf::from(OsString::from_wide(&path[..long]))
        };
        let count = DragQueryFileW(list, u32::MAX, None);
        let paths = (0..count).map(path).filter(|path| !path.as_os_str().is_empty()).collect();
        ReleaseStgMedium(&mut medium);
        paths
    }
}

/// Whether something is dragged from program to program now, such as files; not a window, nor
/// the end of a marked text. Whoever drags it has a window of OLE hold the pointer meanwhile.
pub fn is_carrying() -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: A plain question about the thread in front; `info` carries its size.
    unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && class_of(info.hwndCapture) == "CLIPBRDWNDCLASS"
}

/// Lets the user carry files to another program: the button is down now. That goes on in
/// a thread of its own, so the dock keeps moving. The files are copied or linked, never moved.
/// Call it on the thread that had the pointer, once it has let go of that.
pub fn carry(files: Vec<PathBuf>) {
    // SAFETY: Plain question.
    let from = unsafe { GetCurrentThreadId() };
    with_ole("carry", move || {
        // SAFETY: Balanced calls on this thread. The button that is down belongs to the
        // other thread, so both share what they know about the pointer until the end.
        unsafe {
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            let me = GetCurrentThreadId();
            let shared = AttachThreadInput(me, from, true).as_bool();
            let done = bundle(&files)
                .and_then(|data| SHDoDragDrop(None, &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK).map(drop));
            if shared {
                let _ = AttachThreadInput(me, from, false);
            }
            done
        }
    });
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs, path::Path, rc::Rc};

    use super::*;

    type Heard = Rc<RefCell<Vec<DropNews>>>;

    fn target(takes: bool) -> (IDropTarget, Heard) {
        let heard = Heard::default();
        let to = heard.clone();
        let news = Box::new(move |news| {
            to.borrow_mut().push(news);
            takes
        });
        (Target { hwnd: HWND::default(), news, picture: None, files: Cell::new(None) }.into(), heard)
    }

    /// What the source is told when it lets go over the target.
    fn let_go(target: &IDropTarget, file: &Path, offered: DROPEFFECT) -> DROPEFFECT {
        let (at, none) = (POINTL { x: 7, y: 9 }, MODIFIERKEYS_FLAGS(0));
        let mut effect = offered;
        // SAFETY: As Windows calls them while something is dragged.
        unsafe {
            OleInitialize(None).unwrap();
            let data = bundle(&[file.into()]).unwrap();
            target.DragEnter(&data, none, at, &mut effect).unwrap();
            effect = offered;
            target.DragOver(none, at, &mut effect).unwrap();
            effect = offered;
            target.Drop(&data, none, at, &mut effect).unwrap();
        }
        effect
    }

    #[test]
    fn a_file_is_taken_and_stays_where_it_is() {
        let file = std::env::temp_dir().join(format!("dock-thả-{}.txt", std::process::id()));
        fs::write(&file, "x").unwrap();
        let (takes, heard) = target(true);
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        assert_eq!(let_go(&takes, &file, all), DROPEFFECT_LINK);
        let last = heard.borrow().last().cloned();
        let Some(DropNews::Files(files, (7, 9))) = last else { panic!("{last:?}") };
        assert_eq!(files.iter().map(|f| f.file_name()).collect::<Vec<_>>(), [file.file_name()]);
        assert!(heard.borrow().contains(&DropNews::Over(Some((7, 9)), false)));
        // Who can only move files keeps them.
        assert_eq!(let_go(&takes, &file, DROPEFFECT_MOVE), DROPEFFECT_NONE);
        let (refuses, heard) = target(false);
        assert_eq!(let_go(&refuses, &file, all), DROPEFFECT_NONE);
        assert!(!heard.borrow().iter().any(|news| matches!(news, DropNews::Files(..))));
        assert!(file.exists());
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn files_of_several_folders_go_together_without_those_that_are_gone() {
        let folder = std::env::temp_dir().join(format!("dock-bó-{}", std::process::id()));
        let files = ["a/một.txt", "b/two.txt", "b/three"].map(|name| folder.join(name.replace('/', "\\")));
        fs::create_dir_all(&files[2]).unwrap();
        fs::create_dir_all(folder.join("a")).unwrap();
        files[..2].iter().for_each(|file| fs::write(file, "x").unwrap());
        let mut asked = files.to_vec();
        asked.insert(1, folder.join("gone.txt"));
        // SAFETY: For the calls on this thread.
        unsafe { OleInitialize(None) }.unwrap();
        let names =
            |files: &[PathBuf]| files.iter().map(|file| file.file_name().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(&paths(&bundle(&asked).unwrap())), names(&files));
        assert!(bundle(&asked[1..2]).is_err(), "nothing is left to carry");
        fs::remove_dir_all(folder).unwrap();
    }
}
