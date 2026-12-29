//! How busy and how warm the computer is, what goes over the net, and the battery. All of it
//! is quick enough for the thread that draws.

use std::{
    mem::{replace, size_of},
    time::Instant,
};

use windows::{
    Wdk::Graphics::Direct3D::*,
    Win32::{
        Foundation::{FILETIME, LUID},
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
        },
        NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, MIB_IF_ROW2},
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            SystemInformation::{
                GetLogicalProcessorInformation, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore,
                SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
            },
            Threading::GetSystemTimes,
        },
    },
};

/// Parts of one, and bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub cpu: f32,
    /// Of the busiest part of the busiest graphics card, as Task Manager says it.
    pub gpu: f32,
    pub ram: f32,
    pub ram_used: u64,
    pub ram_all: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
    /// Minutes it still lasts, if Windows can tell.
    pub lasts: Option<u32>,
}

/// `None` on a computer without one.
pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: A valid output.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 128: there is no battery; 255: nothing is known.
    if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
        return None;
    }
    let lasts = Some(status.BatteryLifeTime).filter(|s| *s != u32::MAX && status.ACLineStatus == 0).map(|s| s / 60);
    Some(Battery { percent: status.BatteryLifePercent, plugged: status.ACLineStatus == 1, lasts })
}

/// What Windows says about the real graphics cards.
fn real_cards() -> Vec<DXGI_ADAPTER_DESC1> {
    // SAFETY: Plain COM calls on objects that live until the end.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Vec::new() };
        let all = (0..).map_while(|n| factory.EnumAdapters1(n).ok()).filter_map(|card| card.GetDesc1().ok());
        all.filter(|about| DXGI_ADAPTER_FLAG(about.Flags as i32) != DXGI_ADAPTER_FLAG_SOFTWARE).collect()
    }
}

/// How many cores the processor has, and what the strongest graphics card is called. Takes a few
/// milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub cores: usize,
    pub card: String,
}

pub fn machine() -> Machine {
    let strongest = real_cards().into_iter().max_by_key(|card| card.DedicatedVideoMemory);
    let name = strongest.map(|card| {
        let long = card.Description.iter().position(|unit| *unit == 0).unwrap_or(card.Description.len());
        String::from_utf16_lossy(&card.Description[..long])
    });
    Machine { cores: cores(), card: short_name(&name.unwrap_or_default()) }
}

/// 0 if Windows does not tell.
fn cores() -> usize {
    let mut size = 0;
    // SAFETY: Asks for the size first, and then gives as much.
    let all = unsafe {
        let _ = GetLogicalProcessorInformation(None, &mut size);
        let one = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        let mut all = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); size as usize / one];
        let read = GetLogicalProcessorInformation(Some(all.as_mut_ptr()), &mut size);
        if read.is_ok() { all } else { Vec::new() }
    };
    all.iter().filter(|one| one.Relationship == RelationProcessorCore).count()
}

/// Such as "Arc 140T" for "Intel(R) Arc(TM) 140T GPU (16GB)".
fn short_name(name: &str) -> String {
    let (mut depth, mut open) = (0, String::new());
    for letter in name.chars() {
        match letter {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if depth == 0 => open.push(letter),
            _ => {}
        }
    }
    let known = ["NVIDIA", "Intel", "AMD", "GeForce", "Laptop", "GPU"];
    let words: Vec<_> = open.split_whitespace().filter(|word| !known.contains(word)).collect();
    if words.is_empty() { name.trim().into() } else { words.join(" ") }
}

/// The real graphics cards, and how many engines each has.
fn cards() -> Vec<(LUID, u32)> {
    let mut all: Vec<LUID> = real_cards().into_iter().map(|about| about.AdapterLuid).collect();
    all.dedup();
    all.into_iter().map(|card| (card, engines(card))).collect()
}

fn ask(card: LUID, about: D3DKMT_QUERYSTATISTICS_TYPE, engine: u32) -> Option<D3DKMT_QUERYSTATISTICS> {
    let which = D3DKMT_QUERYSTATISTICS_0 { QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: engine } };
    let mut ask = D3DKMT_QUERYSTATISTICS { Type: about, AdapterLuid: card, Anonymous: which, ..Default::default() };
    // SAFETY: The structure is whole.
    unsafe { D3DKMTQueryStatistics(&raw mut ask) }.is_ok().then_some(ask)
}

fn engines(card: LUID) -> u32 {
    // SAFETY: Windows writes the kind of answer that was asked for.
    let count = |answer: D3DKMT_QUERYSTATISTICS| unsafe { answer.QueryResult.AdapterInformation.NodeCount };
    ask(card, D3DKMT_QUERYSTATISTICS_ADAPTER, 0).map_or(0, count).min(64)
}

/// How long an engine has worked, in ticks of 100 ns.
fn ran(card: LUID, engine: u32) -> Option<i64> {
    // SAFETY: As above.
    let time =
        |answer: D3DKMT_QUERYSTATISTICS| unsafe { answer.QueryResult.NodeInformation.GlobalInformation.RunningTime };
    ask(card, D3DKMT_QUERYSTATISTICS_NODE, engine).map(time)
}

pub struct Meters {
    at: Instant,
    /// Idle and all time of the processor.
    times: (u64, u64),
    /// Each engine of each card, and how long it has worked.
    engines: Vec<(LUID, u32, i64)>,
}

fn times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = <(FILETIME, FILETIME, FILETIME)>::default();
    // SAFETY: Valid outputs.
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let whole = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // The kernel's time holds the idle time.
    (whole(idle), whole(kernel) + whole(user))
}

impl Default for Meters {
    /// The first reading tells about the time since this.
    fn default() -> Self {
        let of = |(card, count)| (0..count).filter_map(move |n| Some((card, n, ran(card, n)?)));
        Self { at: Instant::now(), times: times(), engines: cards().into_iter().flat_map(of).collect() }
    }
}

impl Meters {
    /// The average since the last reading.
    pub fn read(&mut self) -> Reading {
        let passed = replace(&mut self.at, Instant::now()).elapsed().as_nanos() as f64 / 100.0;
        let new = times();
        let (idle, all) = replace(&mut self.times, new);
        let (idle, all) = (new.0.saturating_sub(idle), new.1.saturating_sub(all));
        let cpu = if all == 0 { 0.0 } else { 1.0 - idle as f32 / all as f32 };
        let mut gpu = 0.0_f64;
        for (card, engine, was) in &mut self.engines {
            let Some(now) = ran(*card, *engine) else { continue };
            gpu = gpu.max((now - replace(was, now)) as f64 / passed.max(1.0));
        }
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: The structure carries its size.
        let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };
        let used = memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys);
        Reading {
            cpu: cpu.clamp(0.0, 1.0),
            gpu: (gpu as f32).clamp(0.0, 1.0),
            ram: used as f32 / memory.ullTotalPhys.max(1) as f32,
            ram_used: used,
            ram_all: memory.ullTotalPhys,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Heat {
    /// No card tells.
    #[default]
    Unknown,
    /// It has nothing to do.
    Rests,
    Celsius(f32),
}

/// How warm the graphics card is. One that sleeps is left alone: to ask it would wake it.
pub struct HeatMeter(Vec<(LUID, u32, i64)>);

/// How long all engines of a card have worked.
fn worked(card: LUID, engines: u32) -> i64 {
    (0..engines).filter_map(|engine| ran(card, engine)).sum()
}

impl Default for HeatMeter {
    fn default() -> Self {
        // As far as they have got, or the first reading would wake one that sleeps.
        Self(cards().into_iter().map(|(card, engines)| (card, engines, worked(card, engines))).collect())
    }
}

impl HeatMeter {
    /// The warmest card that works.
    pub fn read(&mut self) -> Heat {
        let (mut rests, mut most) = (false, None);
        self.0.retain_mut(|(card, engines, was)| {
            let now = worked(*card, *engines);
            if now == replace(was, now) {
                rests = true;
                return true;
            }
            let celsius = celsius(*card);
            most = celsius.into_iter().chain(most).reduce(f32::max);
            celsius.is_some()
        });
        most.map_or(if rests { Heat::Rests } else { Heat::Unknown }, Heat::Celsius)
    }
}

/// `None` if the card does not measure it.
fn celsius(card: LUID) -> Option<f32> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: card, ..Default::default() };
    let mut data = D3DKMT_ADAPTER_PERFDATA::default();
    // SAFETY: Whole structures of the sizes given. The card is closed again.
    let known = unsafe {
        D3DKMTOpenAdapterFromLuid(&mut open).ok().ok()?;
        let mut ask = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let known = D3DKMTQueryAdapterInfo(&mut ask).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        known
    };
    // Tenths of a degree.
    (known && (1..2000).contains(&data.Temperature)).then_some(data.Temperature as f32 / 10.0)
}

/// Any address of the internet will do: Windows only looks into its own table, nothing is sent.
const FAR_AWAY: u32 = u32::from_le_bytes([1, 1, 1, 1]);

/// How fast data comes and goes.
pub struct NetSpeed {
    at: Instant,
    /// The connection that leads to the internet, and what went through it in both directions.
    last: Option<(u32, u64, u64)>,
}

fn counts() -> Option<(u32, u64, u64)> {
    let (mut index, mut row) = (0, MIB_IF_ROW2::default());
    // SAFETY: Valid outputs; the number says which connection is meant.
    unsafe {
        if GetBestInterface(FAR_AWAY, &mut index) != 0 {
            return None;
        }
        row.InterfaceIndex = index;
        GetIfEntry2(&mut row).ok().ok()?;
    }
    Some((index, row.InOctets, row.OutOctets))
}

impl Default for NetSpeed {
    fn default() -> Self {
        Self { at: Instant::now(), last: counts() }
    }
}

impl NetSpeed {
    /// Bytes a second that came and went since the last reading. `None` without the internet.
    pub fn read(&mut self) -> Option<(f64, f64)> {
        let passed = replace(&mut self.at, Instant::now()).elapsed().as_secs_f64().max(0.001);
        let new = counts();
        let last = replace(&mut self.last, new);
        let (index, down, up) = new?;
        // Another connection counts from another number.
        let (_, had_down, had_up) = last.filter(|(had, ..)| *had == index).unwrap_or((index, down, up));
        Some((down.saturating_sub(had_down) as f64 / passed, up.saturating_sub(had_up) as f64 / passed))
    }
}

#[cfg(test)]
mod tests {
    use std::{hint::black_box, thread::sleep, time::Duration};

    use super::*;

    #[test]
    fn it_reads_this_computer() {
        let (mut meters, mut heat, mut net) = (Meters::default(), HeatMeter::default(), NetSpeed::default());
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(250) {
            black_box(start);
        }
        let now = meters.read();
        assert!(now.cpu > 0.0 && now.cpu <= 1.0 && (0.0..=1.0).contains(&now.gpu), "{now:?}");
        assert!(now.ram > 0.05 && now.ram < 1.0 && now.ram_used < now.ram_all, "{now:?}");
        if let Heat::Celsius(celsius) = heat.read() {
            assert!((5.0..115.0).contains(&celsius), "{celsius}");
        }
        if let Some((down, up)) = net.read() {
            assert!((0.0..2e9).contains(&down) && (0.0..2e9).contains(&up));
        }
        assert!(battery().is_none_or(|battery| battery.percent <= 100));
    }

    #[test]
    fn a_card_is_called_what_people_call_it() {
        let names = [
            ("Intel(R) Arc(TM) 140T GPU (16GB)", "Arc 140T"),
            ("NVIDIA GeForce RTX 4060 Laptop GPU", "RTX 4060"),
            ("AMD Radeon RX 6600 XT", "Radeon RX 6600 XT"),
            ("Intel(R) UHD Graphics 620", "UHD Graphics 620"),
            ("GPU", "GPU"),
            ("", ""),
        ];
        names.iter().for_each(|(long, short)| assert_eq!(short_name(long), *short));
        let machine = machine();
        assert!((1..=std::thread::available_parallelism().unwrap().get()).contains(&machine.cores), "{machine:?}");
    }

    /// They run on the thread that draws.
    #[test]
    fn a_reading_takes_no_time() {
        let (mut meters, mut net) = (Meters::default(), NetSpeed::default());
        let mut times = Vec::new();
        for _ in 0..40 {
            sleep(Duration::from_millis(2));
            let start = Instant::now();
            black_box((meters.read(), net.read(), battery()));
            times.push(start.elapsed());
        }
        // The other tests run meanwhile, which only ever makes it longer.
        let least = times.into_iter().min().unwrap();
        assert!(least < Duration::from_millis(1), "{least:?}");
    }
}
