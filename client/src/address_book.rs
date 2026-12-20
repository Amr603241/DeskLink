use common::DeviceId;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressBookEntry {
    pub peer_id: DeviceId,
    pub alias: String,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub last_connected_at: u64,
    #[serde(default)]
    pub is_favorite: bool,
}

fn default_group() -> String {
    "عام".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddressBook {
    pub entries: Vec<AddressBookEntry>,
}

impl AddressBook {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("DeskLink").join("address_book.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        self.save_to(&Self::default_path());
    }

    pub fn save_to(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn upsert(&mut self, entry: AddressBookEntry) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.peer_id == entry.peer_id) {
            *existing = entry;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn remove(&mut self, peer_id: &DeviceId) {
        self.entries.retain(|e| &e.peer_id != peer_id);
    }

    pub fn groups(&self) -> Vec<String> {
        let mut out = Vec::new();
        for e in &self.entries {
            let g = if e.group.trim().is_empty() {
                "عام".to_string()
            } else {
                e.group.trim().to_string()
            };
            if !out.contains(&g) {
                out.push(g);
            }
        }
        out
    }

    pub fn search<'a>(
        &'a self,
        query: &str,
        group_filter: Option<&str>,
    ) -> Vec<&'a AddressBookEntry> {
        let q = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                if let Some(g) = group_filter {
                    if !g.is_empty() && e.group != g {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                e.alias.to_lowercase().contains(&q)
                    || e.peer_id.as_str().contains(&q)
                    || e.group.to_lowercase().contains(&q)
                    || e.notes.to_lowercase().contains(&q)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_book_save_load_and_search() {
        let dir = std::env::temp_dir().join("desklink_ab_test");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("address_book.json");
        let _ = fs::remove_file(&path);

        let mut book = AddressBook::default();
        let id1 = DeviceId::new("111222333").unwrap();
        let id2 = DeviceId::new("444555666").unwrap();

        book.upsert(AddressBookEntry {
            peer_id: id1.clone(),
            alias: "مكتب الرياض".into(),
            group: "العمل".into(),
            notes: "جهاز المحاسبة".into(),
            last_connected_at: 1700000000,
            is_favorite: true,
        });
        book.upsert(AddressBookEntry {
            peer_id: id2.clone(),
            alias: "جهاز المنزل".into(),
            group: "شخصي".into(),
            notes: String::new(),
            last_connected_at: 1700000100,
            is_favorite: false,
        });
        book.save_to(&path);

        let loaded = AddressBook::load_from(&path);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.groups(), vec!["العمل".to_string(), "شخصي".to_string()]);
        assert_eq!(loaded.search("الرياض", None).len(), 1);
        assert_eq!(loaded.search("", Some("شخصي")).len(), 1);
        assert_eq!(loaded.search("444555", None).len(), 1);

        let _ = fs::remove_file(&path);
    }
}
