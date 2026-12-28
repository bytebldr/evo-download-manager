use tauri::command;

use edm_core::batch_import::{parse_batch_import, ImportedLink};

const MAX_BATCH_IMPORT_BYTES: usize = 5 * 1024 * 1024; // 5 MiB

#[command]
pub fn parse_batch_import_text(
    content: String,
    format: String,
) -> Result<Vec<ImportedLink>, String> {
    if content.len() > MAX_BATCH_IMPORT_BYTES {
        return Err("Batch import content exceeds 5 MiB size limit".into());
    }
    parse_batch_import(&content, &format)
}
