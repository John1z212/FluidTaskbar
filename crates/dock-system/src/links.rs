//! Wi-Fi, Bluetooth, and how the computer is connected to the net.

use std::time::Duration;

use windows::{
    Devices::Radios::{Radio, RadioKind, RadioState},
    Foundation::TypedEventHandler,
    Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler},
    core::Result,
};

use crate::{log, watch::Watch};

/// Several things change at once when a connection comes or goes.
const SETTLE: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Net {
    #[default]
    None,
    Wired,
    /// Bars from 0 to 5, and the name of the network.
    Wifi(u8, String),
    /// Connected, but not to the internet.
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Wifi,
    Bluetooth,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    /// Whether it is on. `None` if there is none.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub net: Net,
}

/// Those there are, with what tells of their changes, and of those of the net.
pub struct Radios(Vec<(Radio, i64)>, i64);

/// `look` at it now and then: Windows does not tell when the signal gets stronger or weaker.
pub fn watch_links(on: impl Fn(Links) + Send + 'static) -> Watch<Radios> {
    let make = |again: &crate::watch::Again<Radios>| {
        // Without it they can still be seen.
        let _ = Radio::RequestAccessAsync().and_then(|asking| asking.join());
        let hear = |radio: Radio| -> Result<_> {
            let again = again.clone();
            let token = radio.StateChanged(&TypedEventHandler::new(move |_, _| {
                again.look();
                Ok(())
            }))?;
            Ok((radio, token))
        };
        let radios = Radio::GetRadiosAsync()?.join()?.into_iter().map(hear).collect::<Result<_>>()?;
        let again = again.clone();
        let net = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            again.look();
            Ok(())
        }))?;
        Ok(Radios(radios, net))
    };
    Watch::new("links", SETTLE, make, Radios::look, on)
}

impl Watch<Radios> {
    pub fn turn(&self, link: Link, on: bool) {
        self.tell(move |radios| {
            let state = if on { RadioState::On } else { RadioState::Off };
            let turned = radios.of(link).map(|radio| radio.SetStateAsync(state).and_then(|turning| turning.join()));
            if let Some(Err(e)) = turned {
                log!("links: {link:?} could not be turned: {e}");
            }
            true
        });
    }
}

impl Radios {
    fn of(&self, link: Link) -> Option<&Radio> {
        let kind = if link == Link::Wifi { RadioKind::WiFi } else { RadioKind::Bluetooth };
        self.0.iter().map(|(radio, _)| radio).find(|radio| radio.Kind() == Ok(kind))
    }

    fn look(&mut self) -> Links {
        let is_on = |link| self.of(link).and_then(|radio| radio.State().ok()).map(|state| state == RadioState::On);
        Links { wifi: is_on(Link::Wifi), bluetooth: is_on(Link::Bluetooth), net: net() }
    }
}

impl Drop for Radios {
    fn drop(&mut self) {
        for (radio, token) in &self.0 {
            let _ = radio.RemoveStateChanged(*token);
        }
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.1);
    }
}

fn net() -> Net {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else { return Net::None };
    match profile.GetNetworkConnectivityLevel() {
        Ok(NetworkConnectivityLevel::None) | Err(_) => return Net::None,
        Ok(NetworkConnectivityLevel::LocalAccess) => return Net::Local,
        Ok(_) => {}
    }
    if profile.IsWlanConnectionProfile() != Ok(true) {
        return Net::Wired;
    }
    let bars = profile.GetSignalBars().and_then(|bars| bars.Value()).unwrap_or(5);
    Net::Wifi(bars.min(5), profile.ProfileName().unwrap_or_default().to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Says nothing of the names: they are the user's.
    #[test]
    fn it_tells_how_this_computer_is_connected() {
        let (tell, told) = channel();
        let watch = watch_links(move |links| tell.send(links).unwrap_or(()));
        let links = told.recv_timeout(Duration::from_secs(10)).expect("it says nothing");
        if let Net::Wifi(bars, name) = &links.net {
            assert!(*bars <= 5 && !name.is_empty() && links.wifi != Some(false));
        }
        // To be told twice of the same would draw for nothing.
        watch.look();
        let same = told.recv_timeout(Duration::from_millis(600)).is_ok_and(|again| again == links);
        assert!(!same);
    }
}
