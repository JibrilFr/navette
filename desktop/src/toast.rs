//! The notifications of Windows: how they are written, shown, clicked and removed.
//!
//! Their texts can come from another device: they are only ever texts.

use crate::integration::APP_ID;
use crate::trial;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable, Interface as _, Result};

/// The longest title and text, in characters: Windows refuses a notification that is too large.
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 700;
/// How many each group keeps: many files never take the place of the messages of a phone.
const MAX_SHOWN: usize = 50;
const REPLY: &str = "reply";

/// Notifications of the same kind are together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    /// Those of Navette.
    Own,
    /// Those that come from phones.
    Phone,
}

impl Group {
    /// A trial has its own names: it must not remove the notifications of the real one.
    fn name(self) -> HSTRING {
        let name = match self {
            Self::Own => "navette",
            Self::Phone => "phone",
        };
        if trial::directory().is_some() { format!("{name}-{}", std::process::id()).into() } else { name.into() }
    }
}

/// Something to press on a notification.
#[derive(Clone, Debug)]
pub(crate) struct Button {
    pub(crate) text: String,
    /// What is given back when it is pressed.
    pub(crate) argument: String,
}

impl Button {
    pub(crate) fn new(text: impl Into<String>, argument: impl Into<String>) -> Self {
        Self { text: text.into(), argument: argument.into() }
    }
}

/// A notification to show.
#[derive(Clone, Debug, Default)]
pub(crate) struct Toast {
    pub(crate) title: String,
    pub(crate) text: String,
    /// Where it comes from, in small.
    pub(crate) origin: String,
    pub(crate) picture: Option<PathBuf>,
    /// The empty field of an answer, and its button.
    pub(crate) reply: Option<(String, Button)>,
    pub(crate) buttons: Vec<Button>,
    /// In the menu of the notification.
    pub(crate) menu: Vec<Button>,
    /// It goes straight to the list of notifications.
    pub(crate) is_quiet: bool,
}

/// What was pressed. The argument is empty for the notification itself.
pub(crate) struct Pressed {
    pub(crate) argument: String,
    pub(crate) reply: String,
}

impl Toast {
    /// The notification as Windows reads it.
    fn xml(&self) -> String {
        use std::fmt::Write as _;
        let (title, text) = (escape(&cut(&self.title, MAX_TITLE)), escape(&cut(&self.text, MAX_TEXT)));
        let mut visual = format!("<text>{title}</text>");
        if !text.is_empty() {
            let _ = write!(visual, "<text>{text}</text>");
        }
        if !self.origin.is_empty() {
            let _ = write!(visual, r#"<text placement="attribution">{}</text>"#, escape(&self.origin));
        }
        if let Some(picture) = &self.picture {
            let _ = write!(visual, r#"<image src="{}"/>"#, escape(&file_url(picture)));
        }
        let mut actions = String::new();
        if let Some((empty, send)) = &self.reply {
            let (empty, text, argument) = (escape(empty), escape(&send.text), escape(&send.argument));
            let _ = write!(
                actions,
                r#"<input id="{REPLY}" type="text" placeHolderContent="{empty}"/><action content="{text}" arguments="{argument}" hint-inputId="{REPLY}"/>"#
            );
        }
        let places = [(&self.buttons, ""), (&self.menu, r#" placement="contextMenu""#)];
        for (button, place) in places.iter().flat_map(|(buttons, place)| buttons.iter().map(move |one| (one, place))) {
            let (text, argument) = (escape(&button.text), escape(&button.argument));
            let _ = write!(actions, r#"<action content="{text}" arguments="{argument}"{place}/>"#);
        }
        format!(
            r#"<toast><visual><binding template="ToastGeneric">{visual}</binding></visual><actions>{actions}</actions><audio silent="true"/></toast>"#
        )
    }
}

/// Those that can still be clicked, from the oldest. Windows only tells it while they are kept here.
#[derive(Default)]
struct Shown(Vec<Kept>);

struct Kept {
    tag: String,
    group: Group,
    /// The device that it comes from.
    owner: String,
    /// A file that only this notification uses.
    picture: Option<PathBuf>,
    _toast: ToastNotification,
}

impl Shown {
    fn take(&mut self, is_gone: impl Fn(&Kept) -> bool) -> Vec<Kept> {
        self.0.extract_if(.., |kept| is_gone(kept)).collect()
    }

    /// Adds the newest one. Returns the oldest of its group if there are too many.
    fn add(&mut self, new: Kept) -> Option<Kept> {
        let group = new.group;
        self.0.push(new);
        let mut same = self.0.iter().enumerate().filter(|(_, kept)| kept.group == group).map(|(place, _)| place);
        let oldest = same.next()?;
        (same.count() >= MAX_SHOWN).then(|| self.0.remove(oldest))
    }
}

impl Kept {
    /// Its buttons do nothing anymore: it must not stay in Windows.
    fn remove(&self) {
        if let Some(directory) = trial::directory() {
            trial::note(directory, &format!("toast {} removed", self.tag));
        }
        // It may be gone already.
        let _ = ToastNotificationManager::History().and_then(|history| {
            history.RemoveGroupedTagWithId(&self.tag.as_str().into(), &self.group.name(), &APP_ID.into())
        });
        self.erase_picture();
    }

    fn erase_picture(&self) {
        // The next start does it otherwise.
        let _ = self.picture.as_ref().map(std::fs::remove_file);
    }
}

/// The notifications that were shown.
#[derive(Default)]
pub(crate) struct Board {
    shown: Mutex<Shown>,
    count: AtomicU64,
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A name for a notification that nothing replaces.
    pub(crate) fn new_tag(&self) -> String {
        format!("n{}", self.count.fetch_add(1, Ordering::Relaxed))
    }

    /// Shows a notification, instead of the one that has the same tag. `owner` is the device it comes from.
    pub(crate) fn show(
        &self,
        (group, tag, owner): (Group, &str, &str),
        toast: &Toast,
        pressed: impl Fn(Pressed) + Send + Sync + 'static,
    ) {
        // The person may have turned the notifications off.
        let Ok(shown) = show(group, tag, toast, pressed) else { return };
        let (tag, owner, picture) = (tag.to_owned(), owner.to_owned(), toast.picture.clone());
        let mut board = self.lock();
        let replaced = board.take(|kept| kept.tag == tag);
        let oldest = board.add(Kept { tag, group, owner, picture, _toast: shown });
        drop(board);
        // Windows already replaced it.
        replaced.iter().for_each(Kept::erase_picture);
        oldest.iter().for_each(Kept::remove);
    }

    fn remove_those(&self, is_gone: impl Fn(&Kept) -> bool) {
        // Windows can be slow: the others do not wait for it.
        let gone = self.lock().take(is_gone);
        gone.iter().for_each(Kept::remove);
    }

    /// What it says is not useful anymore.
    pub(crate) fn remove(&self, tag: &str) {
        self.remove_those(|kept| kept.tag == tag);
    }

    /// Removes those that show a picture, and the picture.
    pub(crate) fn remove_pictures(&self) {
        self.remove_those(|kept| kept.picture.is_some());
    }

    /// Whether the person did not close it. Windows keeps it in its list after it was shown.
    pub(crate) fn is_displayed(&self, tag: &str) -> bool {
        let group = self.lock().0.iter().find(|kept| kept.tag == tag).map(|kept| kept.group);
        group.is_some_and(|group| !trial::shows_toasts() || is_listed(group, tag).unwrap_or(true))
    }

    /// Removes those of the phones that are not in the network anymore.
    pub(crate) fn keep_phones(&self, devices: &BTreeSet<&str>) {
        self.remove_those(|kept| kept.group == Group::Phone && !devices.contains(kept.owner.as_str()));
    }
}

fn is_listed(group: Group, tag: &str) -> Result<bool> {
    let listed = ToastNotificationManager::History()?.GetHistoryWithId(&APP_ID.into())?;
    let group = group.name();
    Ok(listed.into_iter().any(|toast| {
        toast.Tag().is_ok_and(|other| other.to_string_lossy() == tag) && toast.Group().is_ok_and(|other| other == group)
    }))
}

/// Removes the notifications of the last time: their buttons do nothing anymore.
pub(crate) fn clean() {
    for group in [Group::Own, Group::Phone] {
        // There may be none.
        let _ = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupWithId(&group.name(), &APP_ID.into()));
    }
}

fn show(
    group: Group,
    tag: &str,
    toast: &Toast,
    pressed: impl Fn(Pressed) + Send + Sync + 'static,
) -> Result<ToastNotification> {
    let document = XmlDocument::new()?;
    let xml = toast.xml();
    if let Some(directory) = trial::directory() {
        trial::note(directory, &format!("toast {tag} {}: {xml}", if toast.is_quiet { "quiet" } else { "shown" }));
    }
    document.LoadXml(&xml.into())?;
    let shown = ToastNotification::CreateToastNotification(&document)?;
    shown.SetTag(&tag.into())?;
    shown.SetGroup(&group.name())?;
    shown.SetSuppressPopup(toast.is_quiet)?;
    shown.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, arguments| {
        if let Some(arguments) = arguments.as_ref() {
            pressed(read(&arguments.cast()?)?);
        }
        Ok(())
    }))?;
    if trial::shows_toasts() {
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&shown)?;
    }
    Ok(shown)
}

fn read(arguments: &ToastActivatedEventArgs) -> Result<Pressed> {
    let reply = || arguments.UserInput()?.Lookup(&REPLY.into())?.cast::<IPropertyValue>()?.GetString();
    // Most notifications have no field.
    Ok(Pressed { argument: arguments.Arguments()?.to_string(), reply: reply().unwrap_or_default().to_string() })
}

/// The address of a file, for Windows. Its name can have any character.
fn file_url(path: &Path) -> String {
    use std::fmt::Write as _;
    path.to_string_lossy().bytes().fold("file:///".to_owned(), |mut url, byte| {
        match byte {
            b'\\' => url.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b':' | b'.' | b'-' | b'_' => url.push(char::from(byte)),
            _ => drop(write!(url, "%{byte:02X}")),
        }
        url
    })
}

fn cut(text: &str, length: usize) -> String {
    let mut characters = text.chars();
    let start: String = characters.by_ref().take(length).collect();
    if characters.next().is_some() { start + "…" } else { start }
}

/// Makes a text that can be anywhere in XML, which refuses some characters.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\n' | '\t' => escaped.push(character),
            '\u{fffe}' | '\u{ffff}' => {}
            _ if character.is_control() => {}
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostile_text_stays_a_text() {
        let hostile = "</text><action arguments=\"x\"/> & 'a' \u{0}\u{1b}\u{ffff}\nend";
        let button = || Button::new(hostile, hostile);
        let toast = Toast {
            title: hostile.to_owned(),
            text: hostile.to_owned(),
            origin: hostile.to_owned(),
            picture: Some(PathBuf::from(r#"C:\é "a" & <b>.png"#)),
            reply: Some((hostile.to_owned(), button())),
            buttons: vec![button(), button()],
            menu: vec![button()],
            is_quiet: false,
        };
        let document = XmlDocument::new().unwrap();
        document.LoadXml(&toast.xml().into()).unwrap();
        let count = |name: &str| document.GetElementsByTagName(&name.into()).unwrap().Length().unwrap();
        assert_eq!((count("text"), count("action"), count("input"), count("image")), (3, 4, 1, 1));
        let title = document.GetElementsByTagName(&"text".into()).unwrap().Item(0).unwrap().InnerText().unwrap();
        assert_eq!(title.to_string(), "</text><action arguments=\"x\"/> & 'a' \nend");
    }

    #[test]
    fn what_is_empty_is_not_written() {
        let toast = Toast { title: "a".to_owned(), ..Toast::default() };
        assert_eq!(toast.xml().matches("<text").count(), 1);
    }

    #[test]
    fn a_long_text_is_cut_between_two_characters() {
        assert_eq!((cut("éàü", 2), cut("éàü", 3)), ("éà…".to_owned(), "éàü".to_owned()));
    }

    fn kept(tag: &str, group: Group) -> Kept {
        let toast = ToastNotification::CreateToastNotification(&XmlDocument::new().unwrap()).unwrap();
        Kept { tag: tag.to_owned(), group, owner: String::new(), picture: None, _toast: toast }
    }

    #[test]
    fn many_files_do_not_take_the_place_of_a_message() {
        let mut shown = Shown::default();
        assert!(shown.add(kept("message", Group::Phone)).is_none());
        for number in 0..MAX_SHOWN {
            assert!(shown.add(kept(&number.to_string(), Group::Own)).is_none());
        }
        let oldest = |shown: &mut Shown| shown.add(kept("new", Group::Own)).map(|kept| kept.tag);
        assert_eq!(oldest(&mut shown).as_deref(), Some("0"));
        // What was just shown again is the newest.
        assert_eq!(shown.take(|kept| kept.tag == "1").len(), 1);
        assert!(shown.add(kept("1", Group::Own)).is_none());
        assert_eq!(oldest(&mut shown).as_deref(), Some("2"));
        assert_eq!(shown.take(|kept| kept.group == Group::Phone).len(), 1, "the message is still there");
    }

    #[test]
    fn a_picture_goes_away_with_its_notification() {
        let picture = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        let mut shown = Shown::default();
        shown.add(Kept { picture: Some(picture.to_path_buf()), ..kept("photo", Group::Own) });
        shown.add(kept("message", Group::Phone));
        let mut erase = |tag| shown.take(|kept| kept.tag == tag).iter().for_each(Kept::erase_picture);
        erase("message");
        assert!(picture.exists());
        erase("photo");
        assert!(!picture.exists());
    }

    #[test]
    fn a_path_becomes_an_address() {
        assert_eq!(file_url(Path::new(r"C:\Mes photos\été.jpg")), "file:///C:/Mes%20photos/%C3%A9t%C3%A9.jpg");
    }
}
