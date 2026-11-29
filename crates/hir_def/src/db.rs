//! Database interface for incremental computation

use std::sync::Arc;

use base_db::SourceDatabase;
use base_db::input::FileId;

#[salsa::db]
pub trait HirDefDatabase: SourceDatabase {
    /// Returns the ItemTree for a file.
    fn item_tree(&self, file_id: FileId) -> Arc<crate::item_tree::ItemTree>;
}
