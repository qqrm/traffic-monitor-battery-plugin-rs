//! Passive WinRT BLE watcher; an engine owns its registration and releases it on shutdown.
use super::bluetooth;
use crate::{
    device::PollContext,
    drivers::system::airpods::{self, Advert},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
        BluetoothLEAdvertisementWatcherStatus,
    },
    Foundation::TypedEventHandler,
    Storage::Streams::DataReader,
};
#[derive(Default)]
pub struct AirPods {
    watcher: Option<(BluetoothLEAdvertisementWatcher, i64)>,
    adverts: Arc<Mutex<BTreeMap<u64, Advert>>>,
    start: Option<Instant>,
}
impl Drop for AirPods {
    fn drop(&mut self) {
        if let Some((w, token)) = self.watcher.take() {
            let _ = w.Stop();
            let _ = w.RemoveReceived(token);
        }
    }
}
#[derive(Default)]
struct Paired {
    name: String,
    model: u16,
    connected: bool,
    apple: bool,
}
fn paired() -> Vec<Paired> {
    let mut devices: BTreeMap<String, Paired> = BTreeMap::new();
    for n in bluetooth::nodes()
        .into_iter()
        .filter(|n| n.instance.starts_with("BTHENUM\\"))
    {
        let d = devices.entry(n.container).or_default();
        let id = n.instance.to_ascii_uppercase();
        if let Some((_, suffix)) = id.split_once("_VID&0001004C") {
            d.apple = true;
            d.model = suffix
                .split_once("_PID&")
                .and_then(|(_, s)| s.get(..4))
                .and_then(|s| u16::from_str_radix(s, 16).ok())
                .unwrap_or(0);
        }
        if id.starts_with("BTHENUM\\DEV_") {
            d.name = n.name;
            d.connected = n.connected == Some(true);
        }
    }
    let mut devices: Vec<_> = devices
        .into_values()
        .filter(|d| {
            d.apple && d.model & 0xff00 == 0x2000
                || d.connected
                    && d.model == 0
                    && (d.name.to_uppercase().contains("AIRPODS")
                        || d.name.to_uppercase().contains("BEATS"))
        })
        .collect();
    devices.sort_by_key(|d| !d.connected);
    devices
}
impl AirPods {
    fn ensure_watcher(&mut self) -> windows::core::Result<bool> {
        if let Some((w, _)) = &self.watcher {
            if matches!(
                w.Status()?,
                BluetoothLEAdvertisementWatcherStatus::Stopped
                    | BluetoothLEAdvertisementWatcherStatus::Aborted
            ) {
                w.Start()?;
                return Ok(true);
            }
            return Ok(false);
        }
        let start = *self.start.get_or_insert_with(Instant::now);
        let data = self.adverts.clone();
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        let handler = TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let advertisement = args.Advertisement()?;
            let sections = advertisement.GetManufacturerDataByCompanyId(0x004c)?;
            for i in 0..sections.Size()? {
                let buffer = sections.GetAt(i)?.Data()?;
                let len = buffer.Length()?;
                if len > 1024 {
                    continue;
                }
                let mut bytes = vec![0; len as usize];
                DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
                if let Some(mut advert) = airpods::parse(&bytes) {
                    advert.rssi = args.RawSignalStrengthInDBm()?;
                    advert.tick = start.elapsed().as_millis() as u64;
                    let address = args.BluetoothAddress()?;
                    if let Ok(mut data) = data.lock() {
                        let now = advert.tick;
                        data.insert(address, advert);
                        data.retain(|_, a| now.saturating_sub(a.tick) <= 600_000);
                    }
                }
            }
            Ok(())
        });
        let token = watcher.Received(&handler)?;
        if let Err(error) = watcher.Start() {
            let _ = watcher.RemoveReceived(token);
            return Err(error);
        }
        self.watcher = Some((watcher, token));
        Ok(true)
    }
    fn pick(&self, d: &Paired) -> Option<Advert> {
        let data = self.adverts.lock().ok()?;
        let now = self.start?.elapsed().as_millis() as u64;
        airpods::pick(
            &data.values().cloned().collect::<Vec<_>>(),
            d.model,
            d.connected,
            now,
        )
    }
    pub fn poll(&mut self, ctx: &mut PollContext<'_>) {
        let devices = paired();
        if devices.is_empty() {
            return;
        }
        if self.ensure_watcher() == Ok(true) {
            for _ in 0..15 {
                if devices.iter().any(|d| self.pick(d).is_some()) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        let mut used = BTreeSet::new();
        for d in devices {
            if d.model != 0 && !d.connected && used.contains(&d.model) {
                continue;
            }
            if ctx.ignored.contains(&(0x004c, d.model)) || ctx.ignored.contains(&(0x05ac, d.model))
            {
                continue;
            }
            if let Some(a) = self.pick(&d) {
                if d.model != 0 {
                    used.insert(d.model);
                }
                ctx.out
                    .push(airpods::status(&d.name, d.model, d.connected, &a));
            }
        }
    }
}
