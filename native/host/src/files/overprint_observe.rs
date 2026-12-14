//! Read-only snapshots of the selected PCB through Backplane's own GUI IPC route.
use super::{operation, Failure, Result, BAD, CONFLICT, FORBIDDEN, PCB_LIMIT};
use crate::{
    files::kicad::{canonical, embed, ipc},
    hub::Hub,
};
use serde_json::{json, Value};
use std::path::Path;
static READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
fn document(documents: &Value, path: &str) -> Result<Value> {
    documents.as_array().into_iter().flatten().find(|d| {
        if d["type"]!="DOCTYPE_PCB" {return false;}
        let filename=d["board_filename"].as_str().unwrap_or("");
        let p=if Path::new(filename).is_absolute(){filename.to_string()}else{Path::new(d["project"]["path"].as_str().unwrap_or("")).join(filename).to_string_lossy().into_owned()};
        !filename.is_empty() && canonical::same_file(&p)==canonical::same_file(path)
    }).cloned().ok_or(Failure(CONFLICT,"The selected PCB is not open in Backplane's KiCad editor. Its last Silk geometry is preserved."))
}
pub async fn observe(hub: &Hub, root: &Path, input: &Value) -> Result<Value> {
    if crate::copy::on() {
        return Err(Failure(FORBIDDEN, crate::copy::HOME_ONLY));
    }
    let _slot = READS.try_acquire().map_err(|_| super::BUSY)?;
    let rel = input["path"].as_str().unwrap_or("");
    super::key(hub, root, rel)?;
    let path = Path::new(&canonical::design_root(&root.to_string_lossy()))
        .join(rel)
        .to_string_lossy()
        .into_owned();
    let root = root.to_path_buf();
    let rel = rel.to_string();
    let opened =
        tokio::task::spawn_blocking(move || operation(&root, &json!({"op":"open","path":rel})))
            .await
            .map_err(|_| super::BUSY)??;
    let mut live = None;
    let pro = ipc::pro_of(&path);
    if let Some(route) = embed::gui_route(&pro) {
        let capture = async {
            let reply = embed::gui_call(
                &route,
                "kiapi.common.commands.GetOpenDocuments",
                json!({"type":"DOCTYPE_PCB"}),
            )
            .await;
            if reply["ok"] != true {
                return Err(Failure(
                    CONFLICT,
                    "KiCad is busy. Silk will retry without changing the current artwork.",
                ));
            }
            let doc = document(&reply["message"]["documents"], &path)?;
            let reply = embed::gui_call(
                &route,
                "kiapi.common.commands.SaveDocumentToString",
                json!({"document":doc}),
            )
            .await;
            if reply["ok"] != true {
                return Err(Failure(CONFLICT,"KiCad could not supply its current PCB. The previous Silk geometry is preserved."));
            }
            // Validate the returned document as well, so a tab switch during capture cannot change boards.
            document(&json!([reply["message"]["document"]]), &path)?;
            let contents = reply["message"]["contents"]
                .as_str()
                .ok_or(Failure(BAD, "KiCad returned no board snapshot."))?;
            if contents.len() as u64 > PCB_LIMIT {
                return Err(Failure(BAD, "KiCad returned an invalid or oversized PCB."));
            }
            Ok(contents.to_string())
        };
        live = Some(
            tokio::time::timeout(std::time::Duration::from_secs(12), capture)
                .await
                .map_err(|_| Failure(CONFLICT, "KiCad snapshot timed out. Silk will retry."))??,
        );
        embed::observed(&route);
    } else if embed::gui_starting(&pro) {
        return Err(Failure(
            CONFLICT,
            "KiCad is starting. Silk will reconnect automatically.",
        ));
    }
    overprint_backplane::observe::describe(&opened, live.as_deref(), input["token"].as_str())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serialization_is_a_read_and_does_not_take_agent_write_ownership() {
        assert!(ipc::is_read("kiapi.common.commands.SaveDocumentToString"));
        assert!(!ipc::is_read("kiapi.common.commands.SaveDocument"));
    }
    #[test]
    fn exact_document_identity_excludes_another_project_with_the_same_name() {
        let docs = json!([{"type":"DOCTYPE_PCB","board_filename":"board.kicad_pcb","project":{"path":"/other"}},{"type":"DOCTYPE_PCB","board_filename":"board.kicad_pcb","project":{"path":"/selected"}}]);
        assert_eq!(
            document(&docs, "/selected/board.kicad_pcb").unwrap()["project"]["path"],
            "/selected"
        );
        assert!(document(&docs, "/third/board.kicad_pcb").is_err());
    }
}
