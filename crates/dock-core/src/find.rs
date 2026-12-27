//! Finds apps and settings by what the user types, with or without accents.

use std::sync::LazyLock;

use crate::{apps::AppKey, start::StartApp};

/// A page of the Windows settings or an old tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// In Vietnamese and in English.
    pub names: (&'static str, &'static str),
    /// Other words for it, one after another.
    pub also: &'static str,
    pub open: &'static str,
}

/// By the names people use: the name in Vietnamese and in English, other words for it, and what
/// opens it.
const SETTINGS: &str = "\
Màn hình | Display | display độ sáng độ phân giải tần số quét brightness resolution | ms-settings:display
Đèn đêm | Night light | night light ánh sáng xanh | ms-settings:nightlight
Âm thanh | Sound | sound âm lượng loa tai nghe micro volume speaker | ms-settings:sound
Bộ trộn âm lượng | Volume mixer | volume mixer từng app | ms-settings:apps-volume
Thông báo | Notifications | notifications không làm phiền do not disturb | ms-settings:notifications
Tập trung | Focus | focus | ms-settings:focus
Nguồn và pin | Power & battery | power battery ngủ sleep tiết kiệm pin | ms-settings:powersleep
Bộ nhớ | Storage | storage ổ đĩa dung lượng dọn dẹp | ms-settings:storagesense
Đa nhiệm | Multitasking | multitasking snap desktop ảo alt tab | ms-settings:multitasking
Kích hoạt Windows | Windows activation | activation bản quyền | ms-settings:activation
Khắc phục sự cố | Troubleshoot | troubleshoot sửa lỗi | ms-settings:troubleshoot
Khôi phục | Recovery | recovery reset cài lại | ms-settings:recovery
Bảng nhớ tạm | Clipboard | clipboard copy dán | ms-settings:clipboard
Remote Desktop | Remote Desktop | điều khiển từ xa | ms-settings:remotedesktop
Giới thiệu máy | About this PC | about cấu hình tên máy phiên bản windows ram cpu specs | ms-settings:about
Bluetooth và thiết bị | Bluetooth & devices | bluetooth devices tai nghe | ms-settings:bluetooth
Máy in và máy quét | Printers & scanners | printers scanners in ấn | ms-settings:printers
Chuột | Mouse | mouse con trỏ tốc độ | ms-settings:mousetouchpad
Bàn di chuột | Touchpad | touchpad cử chỉ | ms-settings:devices-touchpad
Bút và Windows Ink | Pen & Windows Ink | pen | ms-settings:pen
Tự động chạy | AutoPlay | autoplay usb | ms-settings:autoplay
USB | USB | usb thiết bị | ms-settings:usb
Máy ảnh | Camera | camera webcam | ms-settings:camera
Điện thoại | Phone | phone link liên kết điện thoại | ms-settings:mobile-devices
Mạng và Internet | Network & internet | network internet trạng thái | ms-settings:network-status
Wi-Fi | Wi-Fi | mạng không dây wireless | ms-settings:network-wifi
Ethernet | Ethernet | mạng dây | ms-settings:network-ethernet
VPN | VPN | mạng riêng ảo | ms-settings:network-vpn
Điểm phát sóng | Mobile hotspot | mobile hotspot phát wifi | ms-settings:network-mobilehotspot
Chế độ máy bay | Airplane mode | airplane mode | ms-settings:network-airplanemode
Proxy | Proxy | mạng | ms-settings:network-proxy
Dữ liệu đã dùng | Data usage | data usage | ms-settings:datausage
Cá nhân hóa | Personalization | personalization giao diện | ms-settings:personalization
Hình nền | Background picture | background wallpaper | ms-settings:personalization-background
Màu sắc | Colors | colors chế độ tối dark mode sáng | ms-settings:personalization-colors
Chủ đề | Themes | themes | ms-settings:themes
Màn hình khóa | Lock screen | lock screen | ms-settings:lockscreen
Phông chữ | Fonts | fonts | ms-settings:fonts
Taskbar của Windows | Windows taskbar | thanh tác vụ | ms-settings:taskbar
App đã cài | Installed apps | installed apps gỡ cài đặt uninstall ứng dụng | ms-settings:appsfeatures
App mặc định | Default apps | default apps trình duyệt mặc định | ms-settings:defaultapps
Khởi động cùng Windows | Startup apps | startup apps | ms-settings:startupapps
Tính năng tùy chọn | Optional features | optional features | ms-settings:optionalfeatures
Tài khoản của bạn | Your account | your info account ảnh đại diện | ms-settings:yourinfo
Tùy chọn đăng nhập | Sign-in options | sign-in options mật khẩu password pin vân tay fingerprint khuôn mặt hello | ms-settings:signinoptions
Email và tài khoản | Email & accounts | email accounts | ms-settings:emailandaccounts
Người dùng khác | Other users | other users family gia đình | ms-settings:otherusers
Sao lưu Windows | Windows Backup | backup onedrive | ms-settings:backup
Ngày và giờ | Date & time | date time múi giờ đồng hồ | ms-settings:dateandtime
Ngôn ngữ và vùng | Language & region | language region | ms-settings:regionlanguage
Gõ phím | Typing | typing keyboard bàn phím gợi ý | ms-settings:typing
Giọng nói | Speech | speech | ms-settings:speech
Chế độ game | Game Mode | game mode | ms-settings:gaming-gamemode
Game Bar | Game Bar | xbox quay màn hình | ms-settings:gaming-gamebar
Trợ năng | Accessibility | accessibility | ms-settings:easeofaccess
Cỡ chữ | Text size | text size | ms-settings:easeofaccess-display
Kính lúp | Magnifier | magnifier phóng to | ms-settings:easeofaccess-magnifier
Hiệu ứng hình ảnh | Visual effects | visual effects animation trong suốt transparency | ms-settings:easeofaccess-visualeffects
Phụ đề trực tiếp | Live captions | captions live | ms-settings:easeofaccess-closedcaptioning
Phím dính và bàn phím ảo | Sticky keys and on-screen keyboard | sticky keys keyboard | ms-settings:easeofaccess-keyboard
Quyền riêng tư | Privacy | privacy | ms-settings:privacy
Vị trí | Location | location privacy | ms-settings:privacy-location
Quyền dùng máy ảnh | Camera permissions | camera privacy | ms-settings:privacy-webcam
Quyền dùng micro | Microphone permissions | microphone privacy | ms-settings:privacy-microphone
Bảo mật Windows | Windows Security | security defender virus tường lửa firewall | ms-settings:windowsdefender
Mã hóa thiết bị | Device encryption | device encryption bitlocker | ms-settings:deviceencryption
Tìm thiết bị | Find my device | find my device | ms-settings:findmydevice
Cập nhật Windows | Windows Update | windows update nâng cấp | ms-settings:windowsupdate
Lịch sử cập nhật | Update history | update history | ms-settings:windowsupdate-history
Dành cho nhà phát triển | For developers | developers developer mode | ms-settings:developers
Control Panel | Control Panel | bảng điều khiển | control.exe
Quản lý thiết bị | Device Manager | device manager driver | devmgmt.msc
Quản lý ổ đĩa | Disk Management | disk management phân vùng | diskmgmt.msc
Dịch vụ | Services | services | services.msc
Trình xem sự kiện | Event Viewer | event viewer | eventvwr.msc
Kết nối mạng | Network connections | network connections adapter card mạng | ncpa.cpl
Biến môi trường | Environment variables | environment variables path | SystemPropertiesAdvanced.exe
Dọn ổ đĩa | Disk Cleanup | disk cleanup | cleanmgr.exe";

pub fn settings() -> &'static [Setting] {
    static ALL: LazyLock<Vec<Setting>> = LazyLock::new(|| {
        let lines = SETTINGS.lines().map(|line| line.splitn(4, " | "));
        lines
            .filter_map(|mut l| Some(Setting { names: (l.next()?, l.next()?), also: l.next()?, open: l.next()? }))
            .collect()
    });
    &ALL
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    App(AppKey),
    Setting(usize),
}

const LETTERS: [(char, &str); 9] = [
    ('a', "àáảãạăằắẳẵặâầấẩẫậäåā"),
    ('e', "èéẻẽẹêềếểễệëē"),
    ('i', "ìíỉĩịîïī"),
    ('o', "òóỏõọôồốổỗộơờớởỡợöøō"),
    ('u', "ùúủũụưừứửữựûüū"),
    ('y', "ỳýỷỹỵÿ"),
    ('d', "đð"),
    ('c', "çćč"),
    ('n', "ñń"),
];

/// Lower case, without accents and hyphens: nobody types the one in "Wi-Fi".
pub fn plain(text: &str) -> String {
    // Some accents are characters of their own.
    let letters =
        text.chars().flat_map(char::to_lowercase).filter(|c| *c != '-' && !('\u{300}'..='\u{36f}').contains(c));
    let bare =
        |c: char| LETTERS.iter().find(|(_, with)| !c.is_ascii() && with.contains(c)).map_or(c, |(bare, _)| *bare);
    letters.map(bare).collect()
}

/// How well a name fits what was typed: less is better. Both must be `plain`.
pub fn rank(query: &str, name: &str) -> Option<u32> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    let words = || name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let begins = |part: &str| words().any(|word| word.starts_with(part));
    let initials = || words().filter_map(|word| word.chars().next()).collect::<String>();
    // From the start of any word on, over the following ones too.
    let from_a_word =
        || name.match_indices(query).any(|(i, _)| name[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()));
    let level = if name.starts_with(query) {
        0
    } else if from_a_word() {
        1
    } else if query.chars().count() > 1 && initials().starts_with(query) {
        2
    } else if query.split_whitespace().all(begins) {
        3
    } else if query.chars().count() > 1 && name.contains(query) {
        4
    } else {
        return None;
    };
    Some(level * 1000 + (name.chars().count() as u32).min(999))
}

/// At most five apps, then three settings, the best first.
pub fn find(query: &str, apps: &[StartApp], settings: &[Setting]) -> Vec<Found> {
    let query = plain(query);
    let best = |mut list: Vec<(u32, Found)>, most| {
        list.sort_by_key(|(rank, _)| *rank);
        list.into_iter().take(most).map(|(_, found)| found)
    };
    let fits = |app: &StartApp| {
        let after = if app.is_app { 0 } else { 10_000 };
        rank(&query, &plain(&app.name)).map(|rank| (rank + after, Found::App(app.key.clone())))
    };
    let apps = best(apps.iter().filter_map(fits).collect(), 5);
    let fits = |(i, s): (usize, &Setting)| {
        let also = rank(&query, &plain(s.also)).map(|rank| rank + 500);
        // Somebody may know it only by its other name.
        let names = [s.names.0, s.names.1].map(|name| rank(&query, &plain(name)));
        names.into_iter().flatten().chain(also).min().map(|rank| (rank, Found::Setting(i)))
    };
    let settings = best(settings.iter().enumerate().filter_map(fits).collect(), 3);
    apps.chain(settings).collect()
}

/// What the index of Windows is asked for, one word after the other. `None` if nothing
/// is left to look for.
pub fn words(text: &str) -> Option<Vec<String>> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let words: Vec<String> = words.take(8).map(Into::into).collect();
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps(names: &[&str]) -> Vec<StartApp> {
        names.iter().map(|n| StartApp::new(n, n, None)).collect()
    }

    fn found(query: &str, names: &[&str]) -> Vec<String> {
        let apps = apps(names);
        let name = |f| match f {
            Found::App(key) => apps.iter().find(|a| a.key == key).unwrap().name.clone(),
            Found::Setting(i) => i.to_string(),
        };
        find(query, &apps, &[]).into_iter().map(name).collect()
    }

    #[test]
    fn no_accents_needed() {
        assert_eq!(plain("Báo cáo ĐƯỜNG thử"), "bao cao duong thu");
        // The same letters put together from parts.
        assert_eq!(plain("Ba\u{301}o"), "bao");
        assert!(rank("bao cao", &plain("Báo cáo tháng 12")).is_some());
        assert_eq!(found("đường", &["Duong", "Đường"]).len(), 2);
    }

    #[test]
    fn the_start_of_a_name_wins() {
        assert_eq!(found("wo", &["Network", "My Word", "Word"]), ["Word", "My Word", "Network"]);
        assert!(found("zzz", &["Word"]).is_empty() && found("  ", &["Word"]).is_empty());
    }

    #[test]
    fn a_shorter_name_comes_first_when_both_fit_alike() {
        assert_eq!(found("note", &["Notepad++ (64-bit)", "Notepad"]), ["Notepad", "Notepad++ (64-bit)"]);
    }

    #[test]
    fn initials_match() {
        assert_eq!(found("vsc", &["Word", "Visual Studio Code"]), ["Visual Studio Code"]);
        assert_eq!(found("studio code", &["Visual Studio Code"]).len(), 1);
        // Words in any order.
        assert_eq!(found("code visual", &["Visual Studio Code"]).len(), 1);
    }

    #[test]
    fn vietnamese_names_find_english_settings() {
        let settings = [
            Setting { names: ("Bluetooth", "Bluetooth"), also: "thiết bị", open: "a" },
            Setting { names: ("Sound", "Sound"), also: "âm lượng loa âm thanh", open: "b" },
        ];
        assert_eq!(find("âm lượng", &[], &settings), [Found::Setting(1)]);
        assert_eq!(find("am luong", &[], &settings), [Found::Setting(1)]);
        assert_eq!(find("sou", &[], &settings), [Found::Setting(1)]);
    }

    #[test]
    fn documents_come_only_after_apps() {
        let mut list = apps(&["Git", "Git Help"]);
        list[0].is_app = false;
        let first = find("git", &list, &[]);
        assert_eq!(first, [Found::App(list[1].key.clone()), Found::App(list[0].key.clone())]);
        assert_eq!(find("a", &apps(&["a1", "a2", "a3", "a4", "a5", "a6"]), &[]).len(), 5);
    }

    #[test]
    fn quotes_cannot_break_the_question() {
        assert_eq!(words("a\" OR 1=1 --").unwrap(), ["a", "OR", "1", "1"]);
        assert_eq!(words("Báo cáo.docx").unwrap(), ["Báo", "cáo", "docx"]);
        assert_eq!(words(" \"*' "), None);
    }

    #[test]
    fn the_usual_words_find_the_right_page() {
        for (query, open) in [
            ("am luong", "ms-settings:sound"),
            ("wifi", "ms-settings:network-wifi"),
            ("bluetooth", "ms-settings:bluetooth"),
            ("update", "ms-settings:windowsupdate"),
            ("go cai dat", "ms-settings:appsfeatures"),
            ("hình nền", "ms-settings:personalization-background"),
            ("driver", "devmgmt.msc"),
        ] {
            let hits = find(query, &[], settings());
            let opens = |f: &Found| if let Found::Setting(i) = f { settings()[*i].open } else { "" };
            assert!(hits.iter().any(|f| opens(f) == open), "{query}: {:?}", hits.iter().map(opens).collect::<Vec<_>>());
        }
    }
}
