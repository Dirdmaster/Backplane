//! Artwork MCP tools use the same executor in the pane and bounded headless helper.
use super::{broker, key, operation};
use crate::{agents::mcp::ToolSet, api::Fut, hub::Hub};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc, time::Duration};

pub fn mutating(name: &str) -> bool {
    name.starts_with("overprint_") && !matches!(name, "overprint_inspect" | "overprint_preview")
}
pub struct Tools(Arc<Hub>);
pub fn register(hub: &Arc<Hub>, ag: &Arc<crate::agents::Agents>) {
    ag.add_tools(Arc::new(Tools(hub.clone())));
}
fn definitions() -> Vec<Value> {
    serde_json::from_str(include_str!("../../../../assets/overprint/tools.json"))
        .expect("compiled tool schemas")
}
fn fail(e: impl ToString) -> (bool, Value) {
    (false, json!({"ok":false,"error":e.to_string()}))
}
fn shape(mut v: Value) -> (bool, Value) {
    let ok = v["ok"] == true;
    if let Some(image) = v.as_object_mut().and_then(|o| o.remove("screenshot")) {
        if image["mimeType"] == "image/png"
            && image["data"].as_str().is_some_and(|s| s.len() <= 650000)
        {
            return (
                ok,
                json!({"$content":[{"type":"text","text":v.to_string()},{"type":"image","mimeType":"image/png","data":image["data"]}]}),
            );
        }
        return fail("Invalid artwork preview.");
    }
    (ok, v)
}
async fn storage(root: PathBuf, input: Value) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || operation(&root, &input).map_err(|e| e.1.to_string()))
        .await
        .map_err(|_| "Artwork storage stopped.".to_string())?
}
impl ToolSet for Tools {
    fn list(&self, _: &str) -> Vec<Value> {
        if super::SDK.is_some() {
            definitions()
        } else {
            vec![]
        }
    }
    fn owns(&self, name: &str) -> bool {
        definitions().iter().any(|v| v["name"] == name)
    }
    fn call<'a>(&'a self, thread: &'a str, name: &'a str, a: &'a Value) -> Fut<'a, (bool, Value)> {
        Box::pin(async move {
            if crate::copy::on() {
                return fail(crate::copy::HOME_ONLY);
            }
            let Some(root) = super::super::root_of(&self.0, thread).await else {
                return fail("This thread has no project folder.");
            };
            let path = a["path"].as_str().unwrap_or("");
            let k = match key(&self.0, &root, path) {
                Ok(k) => k,
                Err(e) => return fail(e.1),
            };
            if mutating(name)
                && !a["expected_revision"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            {
                return fail("Inspect the document and supply its expected_revision.");
            }
            if a.to_string().len() > 4 << 20 {
                return fail("Artwork commands are limited to 4 MB.");
            }
            let deadline = broker::now() + 30_000;
            let command = json!({"tool":name,"args":a,"deadline":deadline,"id":format!("{deadline}-{}",self.0.epoch)});
            let dispatch = match broker::get().dispatch(&k, command) {
                Ok(v) => v,
                Err(e) => return fail(e),
            };
            let broker::Dispatch {
                receiver,
                ownership: _ownership,
            } = dispatch;
            if let Some(rx) = receiver {
                return match tokio::time::timeout(Duration::from_secs(30), rx).await {
                    Ok(Ok(v)) => shape(v),
                    _ => fail(
                        "The editor disconnected or this command expired. Inspect before retrying.",
                    ),
                };
            }
            let mut opened = match storage(root.clone(), json!({"op":"open","path":path})).await {
                Ok(v) => v,
                Err(e) => return fail(e),
            };
            let observed = match super::observe::observe(&self.0, &root, &json!({"path":path})).await { Ok(v)=>v, Err(e)=>return fail(e.1) };
            opened["source"]=observed["source"].clone();
            opened["geometryHash"]=observed["geometryHash"].clone();
            opened["mode"]=observed["mode"].clone();
            let output = match background(&self.0, thread, name, a, &opened, deadline).await {
                Ok(v) => v,
                Err(e) => return fail(e),
            };
            let mut result = output["result"].clone();
            if result["ok"] == true && mutating(name) {
                if !output["document"].is_object() {
                    return fail("The artwork executor returned no document.");
                }
                let latest=match super::observe::observe(&self.0,&root,&json!({"path":path})).await {Ok(v)=>v,Err(e)=>return fail(e.1)};
                if latest["geometryHash"]!=opened["geometryHash"] || latest["mode"]!=opened["mode"] {return fail("KiCad changed during this command. Inspect again before retrying.");}
                let saved=match storage(root,json!({"op":"save","path":path,"sourceHash":opened["sourceHash"],"revision":opened["revision"],"document":output["document"]})).await {Ok(v)=>v,Err(e)=>return fail(e)};
                result["revision"] = json!(format!(
                    "background:{}:{}:{}:0",
                    opened["sourceHash"].as_str().unwrap_or(""),
                    opened["geometryHash"].as_str().unwrap_or(""),
                    saved["revision"].as_str().unwrap_or("empty")
                ));
            }
            shape(result)
        })
    }
}
async fn background(
    hub: &Hub,
    thread: &str,
    tool: &str,
    args: &Value,
    opened: &Value,
    deadline: u64,
) -> Result<Value, String> {
    let helper = crate::term::browser::helper_path().ok_or(
        "Background artwork needs the Backplane browser helper. Build scripts/build-browser.sh.",
    )?;
    let token = tokio::fs::read_to_string(hub.cfg.home.join("token"))
        .await
        .map_err(|_| "The hub credential is unavailable.")?;
    let port = hub
        .cfg
        .listen
        .rsplit(':')
        .next()
        .filter(|s| s.parse::<u16>().is_ok())
        .ok_or("The hub has no local listener.")?;
    let input = json!({"origin":format!("http://127.0.0.1:{port}"),"token":token.trim(),"thread":thread,"tool":tool,"args":args,"opened":opened,"deadline":deadline});
    let mut cmd = crate::proc::tokio_cmd(crate::proc::Kind::Browser, helper);
    cmd.arg("--overprint").kill_on_drop(true);
    let bytes = serde_json::to_vec(&input).map_err(|_| "Invalid artwork request.")?;
    let out = tokio::time::timeout(
        Duration::from_secs(32),
        crate::proc::output_in(&mut cmd, Some(&bytes)),
    )
    .await
    .map_err(|_| "Background artwork timed out.")?
    .map_err(|_| "Background artwork failed to start.")?;
    if out.stdout.len() > 32 << 20 {
        return Err("Artwork response exceeds the size limit.".into());
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|_| "The artwork helper returned an invalid response.".into())
}
