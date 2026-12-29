//! What kind of computer this is, for the log: a mistake often happens only with one version of
//! Windows, one graphics card or one kind of screen.

use windows::{
    Win32::{
        Graphics::{
            Dxgi::{Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, *},
            Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW},
        },
        System::{Registry::*, SystemInformation::*},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::IsUserAnAdmin,
            WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION},
        },
    },
    core::{Interface, PCWSTR, w},
};

use crate::{
    meters::{battery, machine},
    power::mode,
    programs::any_runs,
    state::calm,
};

/// Programs that change the taskbar or the windows, or draw over everything: a mistake may come from
/// both together. Only these are looked for.
const OTHERS: [&str; 34] = [
    "startallbackcfg.exe",
    "startallbackx64.exe",
    "start11.exe",
    "start11_64.exe",
    "startmenu.exe",
    "windhawk.exe",
    "translucenttb.exe",
    "taskbarx.exe",
    "nexus.exe",
    "rocketdock.exe",
    "objectdock.exe",
    "winstep.exe",
    "dock_64.exe",
    "yasb.exe",
    "zebar.exe",
    "komorebi.exe",
    "glazewm.exe",
    "powertoys.exe",
    "powertoys.fancyzones.exe",
    "autohotkey64.exe",
    "autohotkeyu64.exe",
    "rainmeter.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "livelywpf.exe",
    "lively.exe",
    "rtss.exe",
    "msiafterburner.exe",
    "nvidia overlay.exe",
    "obs64.exe",
    "discord.exe",
    "displayfusion.exe",
    "actualmultiplemonitors.exe",
    "ultramon.exe",
];

/// All of it, in a few lines. Takes a while: not for the thread that draws.
pub fn describe() -> String {
    let mut all = vec![windows(), processor(), state()];
    all.extend(cards());
    all.extend(screens());
    let mut running = Vec::new();
    any_runs(|name| {
        let name = name.to_lowercase();
        if OTHERS.contains(&&*name) && !running.contains(&name) {
            running.push(name);
        }
        false
    });
    all.push(format!(
        "beside it: {}",
        if running.is_empty() { "none that is known".into() } else { running.join(", ") }
    ));
    all.join("\n    ")
}

fn windows() -> String {
    let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let text = |name| text_of(key, name);
    let (edition, version, build) = (text(w!("EditionID")), text(w!("DisplayVersion")), text(w!("CurrentBuild")));
    let mut language = [0; 85];
    // SAFETY: A buffer as long as Windows asks for.
    let len = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut language) }.max(1) as usize;
    let language = String::from_utf16_lossy(&language[..len - 1]);
    let part = number_of(HKEY_LOCAL_MACHINE, key, w!("UBR")).unwrap_or(0);
    format!("Windows {edition} {version}, build {build}.{part}, {language}")
}

fn processor() -> String {
    let (cpu, bios) = (w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!(r"HARDWARE\DESCRIPTION\System\BIOS"));
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: The structure carries its size.
    let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    format!(
        "{} {}, {}, {} cores, {} threads, {:.1} GB of memory, {:.1} GB free",
        text_of(bios, w!("SystemManufacturer")),
        text_of(bios, w!("SystemProductName")),
        text_of(cpu, w!("ProcessorNameString")),
        machine().cores,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        gb(memory.ullTotalPhys),
        gb(memory.ullAvailPhys)
    )
}

fn state() -> String {
    let battery = battery().map_or("no battery".into(), |battery| {
        format!("battery {} %{}", battery.percent, if battery.plugged { ", plugged in" } else { "" })
    });
    let look = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let glass = number_of(HKEY_CURRENT_USER, look, w!("EnableTransparency")) != Some(0);
    // SAFETY: Plain questions.
    let (up, admin, remote) =
        unsafe { (GetTickCount64() / 60_000, IsUserAnAdmin().as_bool(), GetSystemMetrics(SM_REMOTESESSION) != 0) };
    format!(
        "up {} h {} min, {battery}, power {:?}, animations {}, transparency {}{}{}",
        up / 60,
        up % 60,
        mode(),
        if calm() { "off" } else { "on" },
        if glass { "on" } else { "off" },
        if admin { ", as administrator" } else { "" },
        if remote { ", remote" } else { "" }
    )
}

fn name(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

fn adapters() -> Vec<IDXGIAdapter1> {
    // SAFETY: Plain calls on objects that live until the end.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Vec::new() };
        (0..).map_while(|n| factory.EnumAdapters1(n).ok()).collect()
    }
}

fn cards() -> Vec<String> {
    let one = |card: IDXGIAdapter1| {
        // SAFETY: Plain questions to a live object.
        let (about, driver) = unsafe { (card.GetDesc1().ok()?, card.CheckInterfaceSupport(&IDXGIDevice::IID)) };
        let driver = driver.map_or("no driver".into(), |v| {
            format!("driver {}.{}.{}.{}", v >> 48, v >> 32 & 0xFFFF, v >> 16 & 0xFFFF, v & 0xFFFF)
        });
        let mb = about.DedicatedVideoMemory >> 20;
        Some(format!(
            "card {} ({:04x}:{:04x}), {mb} MB, {driver}",
            name(&about.Description),
            about.VendorId,
            about.DeviceId
        ))
    };
    adapters().into_iter().filter_map(one).collect()
}

/// Every screen, and the card it hangs on.
pub fn screens() -> Vec<String> {
    let mut all = Vec::new();
    for (n, card) in adapters().into_iter().enumerate() {
        // SAFETY: Plain questions to live objects, with valid outputs.
        unsafe {
            for output in (0..).map_while(|n| card.EnumOutputs(n).ok()) {
                let Ok(about) = output.GetDesc() else { continue };
                let mut how = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let _ = EnumDisplaySettingsW(PCWSTR(about.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut how);
                let (mut dpi, mut same) = (96, 96);
                let _ = GetDpiForMonitor(about.Monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
                let more = output.cast::<IDXGIOutput6>().and_then(|output| output.GetDesc1());
                let hdr = more.as_ref().is_ok_and(|more| more.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                let place = about.DesktopCoordinates;
                all.push(format!(
                    "screen {}x{} at {},{}, {} Hz, {} %, {} bits{}, turned {}, card {n}",
                    place.right - place.left,
                    place.bottom - place.top,
                    place.left,
                    place.top,
                    how.dmDisplayFrequency,
                    dpi * 100 / 96,
                    more.map_or(0, |more| more.BitsPerColor),
                    if hdr { ", HDR" } else { "" },
                    about.Rotation.0
                ));
            }
        }
    }
    all
}

/// Empty if there is none.
fn text_of(key: PCWSTR, value: PCWSTR) -> String {
    let (mut text, mut size) = ([0_u16; 256], 512);
    // SAFETY: Valid texts, and a buffer of the size given.
    let read = unsafe {
        let into = Some(text.as_mut_ptr().cast());
        RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_SZ, None, into, Some(&mut size))
    };
    if read.is_ok() { name(&text).trim().into() } else { String::new() }
}

fn number_of(root: HKEY, key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let (mut number, mut size) = (0_u32, 4);
    // SAFETY: As above.
    unsafe {
        let into = Some((&raw mut number).cast());
        RegGetValueW(root, key, value, RRF_RT_REG_DWORD, None, into, Some(&mut size)).is_ok().then_some(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_is_known_and_its_user_is_not() {
        let all = describe();
        for word in ["Windows ", "build ", " cores", "card ", "beside it: "] {
            assert!(all.contains(word), "no {word}in {all}");
        }
        let user = std::env::var("COMPUTERNAME").unwrap().to_lowercase();
        assert!(!all.to_lowercase().contains(&user));
    }
}
