//! Backplane authentication/project adapter for packaged artwork MCP commands.
use super::canonical_root;
use crate::{agents::mcp::ToolSet, api::Fut, hub::Hub};
pub use overprint_backplane::tools::mutating;
use overprint_backplane::{
    host::{BoxFuture, CommandHost},
    Result,
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Duration};
pub struct Tools(Arc<Hub>);
pub fn register(hub: &Arc<Hub>, ag: &Arc<crate::agents::Agents>) {
    ag.add_tools(Arc::new(Tools(hub.clone())));
}
fn fail(e: impl ToString) -> (bool, Value) {
    (false, json!({"ok":false,"error":e.to_string()}))
}
impl CommandHost for Tools {
    fn observe<'a>(&'a self, root: &'a Path, input: &'a Value) -> BoxFuture<'a, Result<Value>> {
        Box::pin(super::observe::observe(&self.0, root, input))
    }
    fn background<'a>(
        &'a self,
        thread: &'a str,
        tool: &'a str,
        args: &'a Value,
        opened: &'a Value,
        deadline: u64,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(background(&self.0, thread, tool, args, opened, deadline))
    }
}
impl ToolSet for Tools {
    fn list(&self, _: &str) -> Vec<Value> {
        overprint_backplane::tools::definitions()
    }
    fn owns(&self, name: &str) -> bool {
        overprint_backplane::tools::owns(name)
    }
    fn call<'a>(
        &'a self,
        thread: &'a str,
        name: &'a str,
        args: &'a Value,
    ) -> Fut<'a, (bool, Value)> {
        Box::pin(async move {
            if let Err(error) =
                overprint_backplane::resources::check_host_protocol(super::HOST_PROTOCOL)
            {
                return fail(error.1);
            }
            if crate::copy::on() {
                return fail(crate::copy::HOME_ONLY);
            }
            let Some(root) = super::super::root_of(&self.0, thread).await else {
                return fail("This thread has no project folder.");
            };
            let root = match canonical_root(&root) {
                Ok(root) => root,
                Err(e) => return fail(e.1),
            };
            overprint_backplane::commands::execute(
                self,
                &self.0.cfg.home,
                &root,
                thread,
                name,
                args,
            )
            .await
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
) -> overprint_backplane::Result<Value> {
    let helper = crate::term::browser::helper_path().ok_or(overprint_backplane::Failure(
        "503 Service Unavailable",
        "Background artwork needs the Backplane browser helper. Build scripts/build-browser.sh.",
    ))?;
    let token = tokio::fs::read_to_string(hub.cfg.home.join("token"))
        .await
        .map_err(|_| {
            overprint_backplane::Failure(
                "503 Service Unavailable",
                "The hub credential is unavailable.",
            )
        })?;
    let port = hub
        .cfg
        .listen
        .rsplit(':')
        .next()
        .filter(|s| s.parse::<u16>().is_ok())
        .ok_or(overprint_backplane::Failure(
            "503 Service Unavailable",
            "The hub has no local listener.",
        ))?;
    let input = json!({"protocol":super::HOST_PROTOCOL,"origin":format!("http://127.0.0.1:{port}"),"token":token.trim(),"thread":thread,"tool":tool,"args":args,"opened":opened,"deadline":deadline});
    let mut cmd = crate::proc::tokio_cmd(crate::proc::Kind::Browser, helper);
    cmd.arg("--overprint").kill_on_drop(true);
    let bytes = serde_json::to_vec(&input).map_err(|_| {
        overprint_backplane::Failure("503 Service Unavailable", "Invalid artwork request.")
    })?;
    let out = tokio::time::timeout(
        Duration::from_secs(32),
        crate::proc::output_in(&mut cmd, Some(&bytes)),
    )
    .await
    .map_err(|_| {
        overprint_backplane::Failure("503 Service Unavailable", "Background artwork timed out.")
    })?
    .map_err(|_| {
        overprint_backplane::Failure(
            "503 Service Unavailable",
            "Background artwork failed to start.",
        )
    })?;
    if out.stdout.len() > 32 << 20 {
        return Err(overprint_backplane::Failure(
            "413 Payload Too Large",
            "Artwork response exceeds the size limit.",
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|_| {
        overprint_backplane::Failure(
            "503 Service Unavailable",
            "The artwork helper returned an invalid response.",
        )
    })
}
