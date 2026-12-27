//! The Bluetooth devices this computer is paired with, and connecting those that play sound.
//! All others connect by themselves; Windows has no way to ask them.

use std::{collections::BTreeMap, ptr::null_mut, time::Duration};

use windows::{
    Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher},
    Foundation::{IPropertyValue, IReference, TypedEventHandler},
    Win32::{
        Foundation::PROPERTYKEY,
        Media::{Audio::*, KernelStreaming::*},
        System::Com::{CLSCTX_ALL, STGM_READ, StructuredStorage::PropVariantToGUID},
    },
    core::{Array, GUID, HSTRING, IInspectable, Interface, PCWSTR, Result},
};
use windows_collections::{IIterable, IMapView};

use crate::{
    log,
    programs::take,
    sound::devices,
    watch::{Again, Watch},
};

const SETTLE: Duration = Duration::from_millis(200);
/// Of both kinds, the older one and the one that saves power.
const PAIRED: &str = "System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True AND \
    (System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" OR \
    System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\")";
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const CATEGORY: &str = "System.Devices.Aep.Category";
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// `PKEY_Device_ContainerId`: the same for all that belongs to one thing one can touch.
const OWNER: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c), pid: 2 };

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Sound,
    Mouse,
    Keyboard,
    Pad,
    Phone,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Friend {
    /// Names it as long as the dock runs.
    pub id: u128,
    pub name: String,
    pub kind: Kind,
    pub on: bool,
    /// Whether it can be connected from here.
    pub sounds: bool,
    /// In percent, if it tells.
    pub battery: Option<u8>,
}

/// A device as Windows lists it. One with both kinds of Bluetooth is listed twice.
struct Listed {
    name: String,
    owner: GUID,
    kind: Kind,
    on: bool,
}

pub struct Paired {
    watcher: DeviceWatcher,
    all: BTreeMap<String, Listed>,
}

/// Follows the paired devices.
pub fn watch_friends(on: impl Fn(Vec<Friend>) + Send + 'static) -> Watch<Paired> {
    let make = |again: &Again<Paired>| {
        let wanted = [CONNECTED, CONTAINER, CATEGORY].map(HSTRING::from).to_vec();
        let wanted = IIterable::from(wanted);
        let kind = DeviceInformationKind::AssociationEndpoint;
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(PAIRED),
            &wanted,
            kind,
        )?;
        let ears = again.clone();
        watcher.Added(&TypedEventHandler::new(move |_, one: windows::core::Ref<DeviceInformation>| {
            let one = one.ok()?;
            let (id, listed) = (one.Id()?.to_string(), listed(one)?);
            ears.tell(move |paired| {
                paired.all.insert(id, listed);
                true
            });
            Ok(())
        }))?;
        let ears = again.clone();
        watcher.Updated(&TypedEventHandler::new(move |_, one: windows::core::Ref<DeviceInformationUpdate>| {
            let one = one.ok()?;
            let (id, on) = (one.Id()?.to_string(), flag(&one.Properties()?, CONNECTED));
            ears.tell(move |paired| match (paired.all.get_mut(&id), on) {
                (Some(listed), Some(on)) => {
                    listed.on = on;
                    true
                }
                _ => false,
            });
            Ok(())
        }))?;
        let ears = again.clone();
        watcher.Removed(&TypedEventHandler::new(move |_, one: windows::core::Ref<DeviceInformationUpdate>| {
            let id = one.ok()?.Id()?.to_string();
            ears.tell(move |paired| paired.all.remove(&id).is_some());
            Ok(())
        }))?;
        watcher.Start()?;
        Ok(Paired { watcher, all: BTreeMap::new() })
    };
    Watch::new("bluetooth", SETTLE, make, Paired::look, on)
}

impl Watch<Paired> {
    /// Connects one that plays sound, or lets it go.
    pub fn connect(&self, id: u128, on: bool) {
        self.tell(move |_| {
            let what = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
            let asked = ends().unwrap_or_default().into_iter().filter(|(owner, _)| owner.to_u128() == id);
            // One that hears and plays is there several times, and one of them is enough.
            let done = asked.map(|(_, end)| ask(&end, what)).reduce(|a, b| if a.is_ok() { a } else { b });
            if let Some(Err(e)) = done {
                log!("bluetooth: a device could not be connected or let go: {e}");
            }
            true
        });
    }
}

impl Paired {
    fn look(&mut self) -> Vec<Friend> {
        let sounds: Vec<GUID> = ends().unwrap_or_default().into_iter().map(|(owner, _)| owner).collect();
        let mut friends: Vec<Friend> = Vec::new();
        for one in self.all.values().filter(|one| !one.name.trim().is_empty()) {
            let id = one.owner.to_u128();
            if let Some(friend) = friends.iter_mut().find(|friend| id != 0 && friend.id == id) {
                friend.on |= one.on;
                if friend.kind == Kind::Other {
                    friend.kind = one.kind;
                }
                continue;
            }
            let sounds = sounds.contains(&one.owner);
            let kind = if sounds { Kind::Sound } else { one.kind };
            friends.push(Friend { id, name: one.name.clone(), kind, on: one.on, sounds, battery: None });
        }
        for friend in friends.iter_mut().filter(|friend| friend.on) {
            friend.battery = battery(friend.id);
        }
        friends.sort_by_cached_key(|friend| (!friend.on, friend.name.to_lowercase()));
        friends
    }
}

impl Drop for Paired {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
    }
}

type Properties = IMapView<HSTRING, IInspectable>;

fn value<T: windows::core::RuntimeType + 'static>(all: &Properties, name: &str) -> Option<T> {
    all.Lookup(&HSTRING::from(name)).ok()?.cast::<IReference<T>>().ok()?.Value().ok()
}

fn flag(all: &Properties, name: &str) -> Option<bool> {
    value(all, name)
}

fn listed(one: &DeviceInformation) -> Result<Listed> {
    let all = one.Properties()?;
    let mut kinds = Array::new();
    if let Ok(value) = all.Lookup(&HSTRING::from(CATEGORY)).and_then(|value| value.cast::<IPropertyValue>()) {
        let _ = value.GetStringArray(&mut kinds);
    }
    Ok(Listed {
        name: one.Name()?.to_string(),
        owner: value(&all, CONTAINER).unwrap_or(GUID::zeroed()),
        kind: kind(kinds.iter().map(HSTRING::to_string)),
        on: flag(&all, CONNECTED).unwrap_or(false),
    })
}

/// Windows says for example `Audio.Headphone`, and `Input.Mouse`.
fn kind(all: impl Iterator<Item = String>) -> Kind {
    const KINDS: [(&str, Kind); 7] = [
        ("Audio", Kind::Sound),
        ("Headphone", Kind::Sound),
        ("Mouse", Kind::Mouse),
        ("Keyboard", Kind::Keyboard),
        ("Gam", Kind::Pad),
        ("Phone", Kind::Phone),
        ("Smartphone", Kind::Phone),
    ];
    let all = all.collect::<Vec<_>>().join(" ");
    KINDS.iter().find(|(word, _)| all.contains(word)).map_or(Kind::Other, |(_, kind)| *kind)
}

/// Some part of a device may know it.
fn battery(id: u128) -> Option<u8> {
    let of = HSTRING::from(format!("System.Devices.ContainerId:=\"{{{:?}}}\"", GUID::from_u128(id)));
    let wanted = IIterable::from(vec![HSTRING::from(BATTERY)]);
    let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &of,
        &wanted,
        DeviceInformationKind::Device,
    );
    let found = found.ok()?.join().ok()?;
    found.into_iter().find_map(|one| value::<u8>(&one.Properties().ok()?, BATTERY)).filter(|percent| *percent <= 100)
}

/// All that play or hear by Bluetooth, connected or not, and what each belongs to.
fn ends() -> Result<Vec<(GUID, IKsControl)>> {
    let all = devices()?;
    // SAFETY: Plain COM calls; the text of `GetDeviceIdConnectedTo` is ours to free.
    unsafe {
        let ends = all.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))?;
        let read = |n| -> Result<(GUID, IKsControl)> {
            let end = ends.Item(n)?;
            let owner = PropVariantToGUID(&end.OpenPropertyStore(STGM_READ)?.GetValue(&OWNER)?)?;
            let socket = end.Activate::<IDeviceTopology>(CLSCTX_ALL, None)?.GetConnector(0)?;
            let plug = take(socket.GetDeviceIdConnectedTo()?);
            // `bthenum` and `bthhfenum`; all others are always there.
            if !plug.to_lowercase().contains("bth") {
                return Err(windows::Win32::Foundation::ERROR_NOT_FOUND.into());
            }
            let plug = HSTRING::from(plug);
            Ok((owner, all.GetDevice(PCWSTR(plug.as_ptr()))?.Activate(CLSCTX_ALL, None)?))
        };
        Ok((0..ends.GetCount()?).filter_map(|n| read(n).ok()).collect())
    }
}

fn ask(end: &IKsControl, what: KSPROPERTY_BTAUDIO) -> Result<()> {
    let what = KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: what.0 as u32, Flags: KSPROPERTY_TYPE_GET };
    let (what, mut size) = (KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: what } }, 0);
    // SAFETY: `what` is as large as told; the answer has no content.
    unsafe { end.KsProperty(&what, size_of::<KSIDENTIFIER>() as u32, null_mut(), 0, &mut size) }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn what_a_device_is_can_be_told_from_what_windows_says() {
        let of = |words: &[&str]| kind(words.iter().map(|word| word.to_string()));
        assert_eq!(of(&["Audio.Headphone", "Communication.Headset"]), Kind::Sound);
        assert_eq!((of(&["Input.Mouse"]), of(&["Communication.Phone"])), (Kind::Mouse, Kind::Phone));
        assert_eq!((of(&["Input.Gaming"]), of(&[])), (Kind::Pad, Kind::Other));
    }

    /// Connects nothing, and says no names: they are the user's.
    #[test]
    fn the_paired_devices_can_be_read() {
        let (tell, told) = channel();
        let _watch = watch_friends(move |friends| tell.send(friends).unwrap_or(()));
        let mut friends = told.recv_timeout(Duration::from_secs(10)).expect("it says nothing");
        while let Ok(more) = told.recv_timeout(Duration::from_secs(1)) {
            friends = more;
        }
        println!("{} paired, {} play sound", friends.len(), friends.iter().filter(|one| one.sounds).count());
        assert!(friends.iter().all(|one| !one.name.is_empty()));
    }
}
