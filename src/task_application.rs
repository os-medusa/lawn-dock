// SPDX-License-Identifier: MIT
//! Atomic, bounded app metadata. Row IDs are local to a single task binding
//! and revision. The compositor validates membership independently at use.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppMetadata {
    pub owner: u64,
    pub badge: u32,
    pub revision: u32,
    pub has_menu: bool,
    pub rows: Vec<AppMenuRow>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMenuRow {
    pub id: i32,
    pub parent: i32,
    pub enabled: bool,
    pub checked: bool,
    pub separator: bool,
    pub submenu: bool,
    pub label: String,
}
impl AppMetadata {
    pub(crate) fn decode(
        hi: u32,
        lo: u32,
        badge: u32,
        revision: u32,
        has_menu: u32,
        mut bytes: &[u8],
    ) -> Option<Self> {
        let owner = (u64::from(hi) << 32) | u64::from(lo);
        if owner == 0
            || revision == 0
            || badge > 100
            || has_menu > 1
            || bytes.len() > 3000
            || (has_menu == 0 && !bytes.is_empty())
        {
            return None;
        }
        let mut parents = BTreeMap::from([(0, 0)]);
        let mut seen = BTreeSet::new();
        let mut rows = Vec::new();
        while !bytes.is_empty() {
            if rows.len() >= 32 || bytes.len() < 11 {
                return None;
            }
            let id = i32::from_le_bytes(bytes[..4].try_into().ok()?);
            let parent = i32::from_le_bytes(bytes[4..8].try_into().ok()?);
            let flags = bytes[8];
            let n = u16::from_le_bytes(bytes[9..11].try_into().ok()?) as usize;
            let depth = parents.get(&parent)? + 1;
            if id <= 0 || !seen.insert(id) || depth > 4 || flags & !15 != 0 || n > 160 {
                return None;
            }
            let label = std::str::from_utf8(bytes.get(11..11 + n)?).ok()?.to_owned();
            if label.chars().any(|c| {
                c.is_control()
                    || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            }) {
                return None;
            }
            if flags & 8 != 0 {
                parents.insert(id, depth);
            }
            rows.push(AppMenuRow {
                id,
                parent,
                enabled: flags & 1 != 0,
                checked: flags & 2 != 0,
                separator: flags & 4 != 0,
                submenu: flags & 8 != 0,
                label,
            });
            bytes = &bytes[11 + n..];
        }
        Some(Self {
            owner,
            badge,
            revision,
            has_menu: has_menu == 1,
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(bytes: &mut Vec<u8>, id: i32, parent: i32, flags: u8, label: &str) {
        bytes.extend(id.to_le_bytes());
        bytes.extend(parent.to_le_bytes());
        bytes.push(flags);
        bytes.extend((label.len() as u16).to_le_bytes());
        bytes.extend(label.as_bytes());
    }

    #[test]
    fn menu_depth_matches_compositor_snapshot() {
        let mut rows = Vec::new();
        for id in 1..=4 {
            row(&mut rows, id, id - 1, 9, "Menu");
        }
        let metadata = AppMetadata::decode(1, 2, 100, 3, 1, &rows).unwrap();
        assert_eq!(metadata.owner, 0x1_0000_0002);
        assert_eq!(metadata.badge, 100);
        assert_eq!(metadata.revision, 3);
        assert_eq!(metadata.rows.len(), 4);
        row(&mut rows, 5, 4, 1, "Action");
        assert!(AppMetadata::decode(1, 2, 100, 3, 1, &rows).is_none());
    }

    #[test]
    fn menu_identity_and_parent_are_not_inferred() {
        let mut rows = Vec::new();
        row(&mut rows, 1, 0, 1, "Action");
        assert!(AppMetadata::decode(0, 1, 0, 1, 1, &rows).is_some());
        let mut duplicate = rows.clone();
        row(&mut duplicate, 1, 0, 1, "Another");
        assert!(AppMetadata::decode(0, 1, 0, 1, 1, &duplicate).is_none());
        row(&mut rows, 2, 1, 1, "Not a submenu");
        assert!(AppMetadata::decode(0, 1, 0, 1, 1, &rows).is_none());
    }
}
