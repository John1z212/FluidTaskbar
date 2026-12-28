//! The networks around, and what Windows has to be told to join one.

/// How a network is locked, by the numbers of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    None,
    /// Open to everybody, but nobody hears what the others send.
    Private,
    Wpa,
    Wpa2,
    Wpa3,
    /// A company asks for a name, or it is so old that nobody should use it: Windows can do that.
    Other,
}

impl Lock {
    pub fn of(auth: i32) -> Self {
        match auth {
            1 => Self::None,
            4 => Self::Wpa,
            7 => Self::Wpa2,
            9 => Self::Wpa3,
            10 => Self::Private,
            _ => Self::Other,
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::None | Self::Private)
    }
}

/// `CCMP`, unless it is one from before that.
const TKIP: i32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Not always readable: it may be any bytes.
    pub name: String,
    pub id: Vec<u8>,
    /// From 1 to 4.
    pub bars: u8,
    pub lock: Lock,
    pub cipher: i32,
    pub on: bool,
    /// What Windows calls it that was joined before.
    pub known: Option<String>,
    /// Whether Windows joins it by itself. Only certain of the one that is joined.
    pub auto: bool,
}

impl Network {
    /// `quality` is from 0 to 100.
    pub fn bars(quality: u32) -> u8 {
        (quality.min(99) / 25) as u8 + 1
    }
}

/// One of each, as several stations may have the same name: the one that is joined first, then the
/// known and the near ones.
pub fn sorted(all: Vec<Network>) -> Vec<Network> {
    let mut list: Vec<Network> = Vec::new();
    for one in all.into_iter().filter(|one| !one.name.trim().is_empty()) {
        // Windows tells of a network with and without what it knows of it.
        match list.iter_mut().find(|known| known.id == one.id) {
            Some(known) => {
                (known.bars, known.on) = (known.bars.max(one.bars), known.on || one.on);
                known.known = known.known.take().or(one.known);
                known.auto &= one.auto;
            }
            None => list.push(one),
        }
    }
    list.sort_by_key(|one| std::cmp::Reverse((one.on, one.known.is_some(), one.bars)));
    list
}

/// Whether this can be the password of such a network: 8 to 63 letters, or a key of 64 digits.
pub fn can_be_password(text: &str) -> bool {
    let long = text.chars().count();
    text.is_ascii() && ((8..=63).contains(&long) || long == 64 && text.chars().all(|c| c.is_ascii_hexdigit()))
}

fn escaped(text: &str) -> String {
    let letter = |c: char| match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        '\'' => "&apos;".into(),
        _ => c.to_string(),
    };
    text.chars().map(letter).collect()
}

/// What Windows is told of a network it does not know. `None` if it cannot be joined like this.
pub fn profile(network: &Network, password: &str) -> Option<String> {
    let auth = match network.lock {
        Lock::None => "open",
        Lock::Private => "OWE",
        Lock::Wpa => "WPAPSK",
        Lock::Wpa2 => "WPA2PSK",
        Lock::Wpa3 => "WPA3SAE",
        Lock::Other => return None,
    };
    let cipher = match network.lock {
        Lock::None => "none",
        _ if network.cipher == TKIP => "TKIP",
        _ => "AES",
    };
    let key = if network.lock.is_open() {
        String::new()
    } else {
        let kind = if password.len() == 64 { "networkKey" } else { "passPhrase" };
        can_be_password(password).then(|| {
            format!(
                "<sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
                escaped(password)
            )
        })?
    };
    let mode = if network.auto { "auto" } else { "manual" };
    let (name, id) = (escaped(&network.name), network.id.iter().map(|b| format!("{b:02X}")).collect::<String>());
    Some(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name><SSIDConfig><SSID><hex>{id}</hex><name>{name}</name></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security><authEncryption>\
         <authentication>{auth}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX>\
         </authEncryption>{key}</security></MSM></WLANProfile>"
    ))
}

/// Whether Windows joins the network of this profile by itself, as it does unless told otherwise.
pub fn is_auto(profile: &str) -> bool {
    !profile.contains("<connectionMode>manual</connectionMode>")
}

/// The same profile with only that changed. `None` if it is none.
pub fn with_auto(profile: &str, auto: bool) -> Option<String> {
    const END: &str = "</connectionType>";
    let mode = format!("<connectionMode>{}</connectionMode>", if auto { "auto" } else { "manual" });
    let (from, to) = match (profile.find("<connectionMode>"), profile.find("</connectionMode>")) {
        (Some(from), Some(to)) if from < to => (from, to + "</connectionMode>".len()),
        // It may be left out.
        _ => profile.find(END).map(|at| (at + END.len(), at + END.len()))?,
    };
    let new = format!("{}{mode}{}", &profile[..from], &profile[to..]);
    // Only one that is joined by itself can be left by itself for a better one.
    Some(if auto { new } else { new.replace("<autoSwitch>true<", "<autoSwitch>false<") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(name: &str, bars: u8, on: bool, known: bool) -> Network {
        let known = known.then(|| name.to_string());
        Network { name: name.into(), id: name.into(), bars, lock: Lock::Wpa2, cipher: 4, on, known, auto: true }
    }

    #[test]
    fn each_network_stands_there_once() {
        let all = vec![
            network("xa", 1, false, false),
            network("gần", 4, false, false),
            network("nhà", 2, false, true),
            network("đang", 1, false, false),
            network("đang", 3, true, true),
            network(" ", 4, false, false),
        ];
        let list = sorted(all);
        assert_eq!(list.iter().map(|one| &*one.name).collect::<Vec<_>>(), ["đang", "nhà", "gần", "xa"]);
        assert_eq!((list[0].bars, list[0].on, list[0].known.as_deref()), (3, true, Some("đang")));
        assert_eq!([0, 24, 25, 60, 99, 100].map(Network::bars), [1, 1, 2, 3, 4, 4]);
    }

    #[test]
    fn a_password_is_checked_before_windows_hears_it() {
        assert!(can_be_password("12345678") && can_be_password(&"a".repeat(64)));
        assert!(!can_be_password("1234567") && !can_be_password(&"g".repeat(64)) && !can_be_password("mậtkhẩu99"));
    }

    #[test]
    fn what_windows_is_told_is_whole_whatever_the_names_are() {
        let odd = Network { name: "A&B<\"'>".into(), id: vec![0x41, 0xFF], ..network("", 1, false, false) };
        let told = profile(&odd, "p<&>\"'12").unwrap();
        assert!(told.contains("<name>A&amp;B&lt;&quot;&apos;&gt;</name>") && told.contains("<hex>41FF</hex>"));
        assert!(told.contains("<keyMaterial>p&lt;&amp;&gt;&quot;&apos;12</keyMaterial>") && told.contains("WPA2PSK"));
        assert_eq!(profile(&odd, "short"), None);
        assert!(is_auto(&told) && !is_auto(&profile(&Network { auto: false, ..odd.clone() }, "12345678").unwrap()));
        let open = Network { lock: Lock::of(1), ..odd.clone() };
        assert!(profile(&open, "").is_some_and(|told| !told.contains("sharedKey") && told.contains(">none<")));
        assert_eq!(profile(&Network { lock: Lock::of(6), ..odd }, "12345678"), None);
    }

    #[test]
    fn only_whether_it_is_joined_by_itself_changes_in_a_profile() {
        let of = |mode: &str| format!("<a><connectionType>ESS</connectionType>{mode}<MSM>key</MSM></a>");
        let (auto, manual) =
            (of("<connectionMode>auto</connectionMode>"), of("<connectionMode>manual</connectionMode>"));
        assert_eq!((with_auto(&auto, false), with_auto(&manual, true)), (Some(manual.clone()), Some(auto.clone())));
        assert_eq!(with_auto(&of(""), false), Some(manual.clone()));
        assert!(is_auto(&auto) && is_auto(&of("")) && !is_auto(&manual));
        let switches = of("<connectionMode>auto</connectionMode><autoSwitch>true</autoSwitch>");
        assert!(with_auto(&switches, false).unwrap().contains("manual</connectionMode><autoSwitch>false<"));
        assert_eq!(with_auto("nothing", true), None);
    }
}
