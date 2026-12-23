//! Opening what was received. A large item takes seconds, so it is opened apart from the engine.

use super::inbox::Key;
use super::preparing::Body;
use super::{
    AcceptedItem, AckOutcome, Candidate, Clock, CopiedAt, Engine, Event, Kind, MAX_SMALL_ITEM, Message, Output,
    RELAY_MAX_PADDED_LEN, ReceivedFile, Route, Zeroizing, packets,
};
use crate::packets::Opening;
use crate::storage::sync_directory;
use crate::{Error, Result};
use navette_core::id::ItemId;
use std::fs::{self, File};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Items up to this length are opened in memory, so that a short secret is never written anywhere in clear.
const IN_MEMORY: u64 = 16 * 1024 * 1024;

/// Where the content of an item is while it is verified.
enum Opened {
    Memory(Zeroizing<Vec<u8>>),
    /// It is erased unless it is kept.
    File(Body),
}

/// A large item to open: call [`Self::run`] on another thread, then [`Engine::opened`].
pub struct LargeItem {
    key: Key,
    item: ItemId,
    opening: Opening,
    content: Body,
    is_stopped: Arc<AtomicBool>,
    result: Result<()>,
}

impl std::fmt::Debug for LargeItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LargeItem({:?})", self.item)
    }
}

impl LargeItem {
    /// Verifies its content and writes it. This takes a few seconds.
    pub fn run(&mut self) {
        self.result = self.open();
    }

    fn open(&mut self) -> Result<()> {
        let mut file = File::create(self.content.path())?;
        self.opening.run(&mut file, &self.is_stopped)?;
        Ok(file.sync_all()?)
    }
}

impl Engine {
    /// Opens a complete item. Returns whether it is finished: a large one is opened apart.
    pub(super) fn open_item(&mut self, key: Key, length: u64, clock: Clock) -> Result<bool> {
        let packet = self.inbox.path(key);
        let item = packets::read_item(&packet)?.item_id();
        if self.inbox.files().iter().any(|file| file.item == item) {
            return Err(navette_core::Error::Replayed.into());
        }
        if self.inbox.is_item_opening(item) {
            // It came through both ways: what happens to the first one says what to do with this one.
            self.inbox.set_opening(key, item);
            self.say_verifying(key, length);
            return Ok(false);
        }
        let max = if key.route == Route::Local { u64::MAX } else { RELAY_MAX_PADDED_LEN };
        let mut opening = Opening::start(&self.membership, &packet, max, clock.wall)?;
        if length > IN_MEMORY {
            self.inbox.set_opening(key, item);
            self.say_verifying(key, length);
            let (content, is_stopped) = (Body(self.inbox.file_path(item)), Arc::clone(&self.is_stopped));
            // It is an error until it has run.
            let result = Err(Error::Damaged);
            let large = LargeItem { key, item, opening, content, is_stopped, result };
            self.output.push_back(Output::Open(Box::new(large)));
            return Ok(false);
        }
        let mut content = Zeroizing::new(Vec::with_capacity(usize::try_from(length).unwrap_or_default()));
        opening.run(&mut *content, &AtomicBool::new(false))?;
        self.accept(key, item, opening, Opened::Memory(content), length, clock)?;
        Ok(true)
    }

    /// A large item was opened, or could not be.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn opened(&mut self, item: LargeItem, clock: Clock) -> Result<()> {
        let LargeItem { key, item, opening, content, result, .. } = item;
        if !self.inbox.is_item_opening(item) {
            // It was stopped.
            return Ok(());
        }
        let others = self.inbox.opened(key, item);
        let length = self.inbox.length(key);
        let result = match (result, length) {
            (Ok(()), Ok(length)) => self.accept(key, item, opening, Opened::File(content), length, clock),
            (Err(error), _) | (_, Err(error)) => {
                drop(content);
                Err(error)
            }
        };
        let mut result = self.packet_used(key, result.map(|()| true), clock);
        for other in others {
            result = result.and(self.open_packet(other, true, clock));
        }
        result
    }

    /// Stops what is being opened: it is received again later.
    pub(crate) fn stop_opening(&mut self) {
        self.is_stopped.store(true, Ordering::Relaxed);
        self.is_stopped = Arc::default();
        self.inbox.forget_opening();
    }

    /// Uses the content of an item that was verified.
    fn accept(
        &mut self,
        key: Key,
        item_id: ItemId,
        opening: Opening,
        output: Opened,
        length: u64,
        clock: Clock,
    ) -> Result<()> {
        let path = self.inbox.file_path(item_id);
        let inbox = &mut self.inbox;
        let mut file = None;
        let accepted = opening.finish(&mut self.membership, clock.wall, |storage, item| {
            let Kind::File { name } = &item.description().kind else {
                // Only files can be larger than what the relay takes.
                let is_message = item.description().kind == Kind::Message;
                let is_small = length <= if is_message { MAX_SMALL_ITEM } else { RELAY_MAX_PADDED_LEN };
                return if is_small { Ok(()) } else { Err(navette_core::Error::TooLarge.into()) };
            };
            if let Opened::Memory(content) = &output {
                let mut file = File::create(&path)?;
                file.write_all(content)?;
                file.sync_all()?;
            }
            sync_directory(path.parent().ok_or(Error::Damaged)?)?;
            let mime_type = item.description().mime_type.clone();
            let (sender, name) = (item.sender(), name.clone());
            let received = ReceivedFile { item: item_id, sender, name, mime_type, path: path.clone() };
            inbox.add_file(storage, received.clone())?;
            file = Some(received);
            Ok(())
        });
        let accepted = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                self.inbox.remove_file(self.membership.storage(), item_id)?;
                return Err(error);
            }
        };
        if let Some(file) = file {
            if let Opened::File(content) = output {
                content.keep();
            }
            self.event(Event::File(file));
            return self.acknowledge(&accepted, AckOutcome::Kept, clock);
        }
        let content = match output {
            Opened::Memory(content) => content,
            Opened::File(file) => Zeroizing::new(fs::read(file.path())?),
        };
        self.use_content(key, accepted, content, clock)
    }

    /// Uses a message, a text or an image.
    fn use_content(&mut self, key: Key, item: AcceptedItem, content: Zeroizing<Vec<u8>>, clock: Clock) -> Result<()> {
        if item.description().kind == Kind::Message {
            // A later version can say something that this one does not understand.
            if let Ok(Some(message)) = Message::decode(&content) {
                let (sender, created_at) = (item.sender(), item.created_at());
                self.event(Event::Message { sender, created_at, message });
            }
            return self.acknowledge(&item, AckOutcome::Kept, clock);
        }
        let copied_at = CopiedAt::there(self.inbox.copied_at(key), item.sender(), item.created_at());
        let candidate = Candidate { received_at: clock.steady, copied_at, item, content };
        let is_later = self.candidate.as_ref().is_none_or(|other| candidate.copied_at.replaces(&other.copied_at));
        let superseded = if is_later { self.candidate.replace(candidate) } else { Some(candidate) };
        if let Some(superseded) = superseded {
            self.acknowledge(&superseded.item, AckOutcome::Superseded, clock)?;
        }
        self.place_candidate(clock)
    }
}
