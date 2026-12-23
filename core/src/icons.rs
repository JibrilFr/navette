//! The icons that both screens must show when a device is added (`docs/protocol.md` §9.4).

/// How many icons are compared.
pub const CHECK_LEN: usize = 4;

/// Every icon, in the order of the protocol. The apps have a picture and a translated name for each.
pub const ICONS: [&str; 64] = [
    "star",
    "heart",
    "sun",
    "cloud",
    "fire",
    "snowflake",
    "rainbow",
    "umbrella",
    "tree",
    "cactus",
    "sunflower",
    "mushroom",
    "apple",
    "banana",
    "strawberry",
    "carrot",
    "cheese",
    "pizza",
    "ice-cream",
    "cake",
    "cup",
    "cat",
    "fish",
    "elephant",
    "penguin",
    "butterfly",
    "turtle",
    "snail",
    "octopus",
    "giraffe",
    "house",
    "tent",
    "bicycle",
    "car",
    "airplane",
    "sailboat",
    "rocket",
    "key",
    "scissors",
    "hammer",
    "magnet",
    "light-bulb",
    "alarm-clock",
    "bell",
    "computer",
    "telephone",
    "camera",
    "headphones",
    "guitar",
    "trumpet",
    "drum",
    "book",
    "pencil",
    "envelope",
    "folder",
    "gift",
    "balloon",
    "crown",
    "glasses",
    "boot",
    "football",
    "dice",
    "puzzle",
    "anchor",
];

/// Which icons to show, as positions in [`ICONS`].
pub type CheckIcons = [u8; CHECK_LEN];

/// Takes 6 bits for each icon, the first bits first.
pub(crate) fn choose(hash: &[u8; 32]) -> CheckIcons {
    let [first, second, third, ..] = *hash;
    [first >> 2, (first & 3) << 4 | second >> 4, (second & 15) << 2 | third >> 6, third & 63]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_icon_is_different() {
        assert_eq!(BTreeSet::from(ICONS).len(), 64);
    }

    #[test]
    fn icons_follow_the_bits() {
        let mut hash = [0xff; 32];
        hash[..3].copy_from_slice(&[0b0000_0100, 0b0010_0000, 0b1111_1111]);
        assert_eq!(choose(&hash), [1, 2, 3, 63]);
    }
}
