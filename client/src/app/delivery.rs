//! How far what this device sent went.

use crate::Result;
use crate::engine::{Engine, Sent};
use navette_core::cbor::{Reader, Writer};
use navette_core::id::{DeviceId, ItemId};
use std::path::PathBuf;

/// How far something went. The devices are given by name.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Delivery {
    /// It was received here, or sent by a version that did not follow what it sent.
    #[default]
    Unknown,
    /// It is on its way to these devices, which are connected.
    Sending {
        /// Those that do not have it yet.
        devices: Vec<String>,
    },
    /// It goes to these devices when they are back.
    Waiting {
        /// Those that do not have it yet.
        devices: Vec<String>,
        /// The relay keeps it for them: this device can be turned off.
        is_stored: bool,
    },
    /// Every device has it.
    Arrived,
    /// A later copy replaced it before it arrived.
    Replaced,
    /// These devices will not get it.
    Missed {
        /// Those that do not have it.
        devices: Vec<String>,
        /// It can be sent to them again.
        can_resend: bool,
    },
    /// The person did not want it on these devices.
    Refused {
        /// Those that do not have it.
        devices: Vec<String>,
    },
    /// The person stopped it here.
    Cancelled,
}

impl std::fmt::Debug for Delivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, devices) = match self {
            Self::Unknown => ("Unknown", 0),
            Self::Sending { devices } => ("Sending", devices.len()),
            Self::Waiting { devices, .. } => ("Waiting", devices.len()),
            Self::Arrived => ("Arrived", 0),
            Self::Replaced => ("Replaced", 0),
            Self::Missed { devices, .. } => ("Missed", devices.len()),
            Self::Refused { devices } => ("Refused", devices.len()),
            Self::Cancelled => ("Cancelled", 0),
        };
        write!(f, "{name}({devices} devices)")
    }
}

/// A device that something goes to.
#[derive(Clone, PartialEq, Eq)]
struct Target {
    id: DeviceId,
    /// Kept here: it is still shown after the device was removed.
    name: String,
    item: ItemId,
    /// The relay has the item.
    is_stored: bool,
    /// One of the two devices was removed: it cannot be sent again.
    is_gone: bool,
}

/// What is followed of something that was sent.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Sending {
    waiting: Vec<Target>,
    missed: Vec<Target>,
    refused: Vec<Target>,
    has_arrived: bool,
    is_replaced: bool,
    is_cancelled: bool,
    /// The file on this device and its MIME type, to send it again.
    pub(super) source: Option<(PathBuf, Option<String>)>,
}

/// What happened to an item.
#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    Stored,
    Delivered(DeviceId),
    Refused(DeviceId),
    Replaced,
    Cancelled,
    /// This device, or the one it goes to, was removed.
    Gone(DeviceId),
    Lost,
}

impl Sending {
    /// Follows what was just sent to these devices.
    pub(super) fn new(engine: &Engine, sent: &Sent, devices: &[(DeviceId, String)]) -> Self {
        let target = |(id, name): &(DeviceId, String), item| {
            let (is_stored, is_gone) = (false, false);
            Target { id: *id, name: name.clone(), item, is_stored, is_gone }
        };
        let awaited: Vec<(ItemId, Vec<DeviceId>)> =
            sent.items.iter().map(|item| (*item, engine.awaited(*item))).collect();
        let (mut waiting, mut missed) = (Vec::new(), Vec::new());
        for device in devices {
            match awaited.iter().find(|(_, awaited)| awaited.contains(&device.0)) {
                Some((item, _)) => waiting.push(target(device, *item)),
                // It never connected, or not for a long time: this device does not have its current key.
                None => missed.push(target(device, ItemId([0; 16]))),
            }
        }
        Self { waiting, missed, ..Self::default() }
    }

    /// The items that did not reach every device.
    pub(super) fn awaited(&self) -> Vec<ItemId> {
        let mut items: Vec<_> = self.waiting.iter().map(|target| target.item).collect();
        items.dedup();
        items
    }

    /// Returns whether it changed something.
    pub(super) fn update(&mut self, item: ItemId, step: Step) -> bool {
        let is_about = |target: &Target| {
            let is_for = |device| target.id == device;
            let is_other =
                matches!(step, Step::Delivered(device) | Step::Refused(device) | Step::Gone(device) if !is_for(device));
            target.item == item && !is_other
        };
        if !self.waiting.iter().any(is_about) {
            return false;
        }
        if let Step::Stored = step {
            self.waiting.iter_mut().filter(|target| target.item == item).for_each(|target| target.is_stored = true);
            return true;
        }
        let (mut ended, waiting): (Vec<_>, _) = std::mem::take(&mut self.waiting).into_iter().partition(is_about);
        self.waiting = waiting;
        match step {
            Step::Delivered(_) => self.has_arrived = true,
            Step::Refused(_) => self.refused.extend(ended),
            Step::Replaced => self.is_replaced = true,
            Step::Cancelled => self.is_cancelled = true,
            Step::Lost => self.missed.extend(ended),
            Step::Gone(_) => {
                for target in &mut ended {
                    target.is_gone = true;
                }
                self.missed.extend(ended);
            }
            Step::Stored => {}
        }
        true
    }

    /// After a restart, whether the engine still follows it.
    pub(super) fn is_followed(&self, engine: &Engine) -> bool {
        self.waiting.iter().all(|target| engine.awaited(target.item).contains(&target.id))
    }

    /// The devices that will not get it.
    pub(super) fn missed(&self) -> Vec<DeviceId> {
        self.missed.iter().filter(|target| !target.is_gone).map(|target| target.id).collect()
    }

    pub(super) fn delivery(&self, connected: &[DeviceId], has_content: bool) -> Delivery {
        let names = |targets: &[&Target]| targets.iter().map(|target| target.name.clone()).collect();
        let near: Vec<&Target> = self.waiting.iter().filter(|target| connected.contains(&target.id)).collect();
        if !near.is_empty() {
            return Delivery::Sending { devices: names(&near) };
        }
        let waiting: Vec<&Target> = self.waiting.iter().collect();
        if !waiting.is_empty() {
            let is_stored = waiting.iter().all(|target| target.is_stored);
            return Delivery::Waiting { devices: names(&waiting), is_stored };
        }
        if self.is_cancelled {
            return Delivery::Cancelled;
        }
        let (gone, missed): (Vec<&Target>, Vec<&Target>) = self.missed.iter().partition(|target| target.is_gone);
        if !missed.is_empty() {
            let can_resend = has_content || self.source.as_ref().is_some_and(|(path, _)| path.exists());
            return Delivery::Missed { devices: names(&missed), can_resend };
        }
        if !self.refused.is_empty() {
            return Delivery::Refused { devices: names(&self.refused.iter().collect::<Vec<_>>()) };
        }
        match (self.has_arrived, self.is_replaced) {
            (false, true) => Delivery::Replaced,
            // What happened to the others matters more.
            (false, false) if !gone.is_empty() => Delivery::Missed { devices: names(&gone), can_resend: false },
            _ => Delivery::Arrived,
        }
    }

    pub(super) fn write(&self, writer: &mut Writer) {
        writer.array(5);
        writer.array(3);
        for targets in [&self.waiting, &self.missed, &self.refused] {
            writer.array(targets.len());
            for target in targets {
                writer.array(4).bytes(target.id.as_bytes()).text(&target.name).bytes(target.item.as_bytes());
                writer.uint(u64::from(target.is_stored) | if target.is_gone { 2 } else { 0 });
            }
        }
        for flag in [self.has_arrived, self.is_replaced, self.is_cancelled] {
            writer.uint(u64::from(flag));
        }
        match &self.source {
            Some((path, mime_type)) => {
                writer.array(2).text(&path.to_string_lossy()).text(mime_type.as_deref().unwrap_or_default());
            }
            None => {
                writer.null();
            }
        }
    }

    pub(super) fn read(reader: &mut Reader<'_>) -> Result<Self> {
        reader.array_of(5)?;
        let targets = |reader: &mut Reader<'_>| -> Result<Vec<Target>> {
            let read = |reader: &mut Reader<'_>| -> Result<Target> {
                reader.array_of(4)?;
                let (id, name) = (DeviceId(reader.fixed()?), reader.text()?.to_owned());
                let (item, flags) = (ItemId(reader.fixed()?), reader.uint()?);
                Ok(Target { id, name, item, is_stored: flags & 1 != 0, is_gone: flags & 2 != 0 })
            };
            (0..reader.array()?).map(|_| read(reader)).collect()
        };
        reader.array_of(3)?;
        let (waiting, missed, refused) = (targets(reader)?, targets(reader)?, targets(reader)?);
        let flag = |reader: &mut Reader<'_>| -> Result<bool> { Ok(reader.uint()? == 1) };
        let (has_arrived, is_replaced, is_cancelled) = (flag(reader)?, flag(reader)?, flag(reader)?);
        let source = if reader.take_null() {
            None
        } else {
            reader.array_of(2)?;
            let path = PathBuf::from(reader.text()?);
            Some((path, Some(reader.text()?.to_owned()).filter(|mime_type| !mime_type.is_empty())))
        };
        Ok(Self { waiting, missed, refused, has_arrived, is_replaced, is_cancelled, source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: ItemId = ItemId([1; 16]);

    fn sending(count: u8) -> Sending {
        let target = |number: u8| Target {
            id: DeviceId([number; 16]),
            name: format!("device {number}"),
            item: ITEM,
            is_stored: false,
            is_gone: false,
        };
        Sending { waiting: (0..count).map(target).collect(), ..Sending::default() }
    }

    #[test]
    fn a_device_that_was_removed_only_matters_if_it_was_the_only_one() {
        let [first, second] = [0, 1].map(|number| DeviceId([number; 16]));
        let mut one = sending(1);
        assert!(one.update(ITEM, Step::Gone(first)));
        let missed = Delivery::Missed { devices: vec!["device 0".to_owned()], can_resend: false };
        assert!(one.delivery(&[], true) == missed && one.missed().is_empty());

        let mut two = sending(2);
        assert!(two.update(ITEM, Step::Gone(first)) && !two.update(ITEM, Step::Gone(first)));
        let waiting = Delivery::Waiting { devices: vec!["device 1".to_owned()], is_stored: false };
        assert_eq!(two.delivery(&[], true), waiting);
        let mut writer = Writer::new();
        two.write(&mut writer);
        let mut read = Sending::read(&mut Reader::new(&writer.into_bytes())).unwrap();
        assert!(read == two);
        read.update(ITEM, Step::Lost);
        assert!(
            read.missed() == [second] && matches!(read.delivery(&[], true), Delivery::Missed { can_resend: true, .. })
        );
        two.update(ITEM, Step::Delivered(second));
        assert_eq!(two.delivery(&[], true), Delivery::Arrived);
    }
}
