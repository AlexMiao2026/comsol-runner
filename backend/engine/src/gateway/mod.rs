//! The coordinator assigns each project and session to its authenticated helper.
//! Only a live local command can grant a file destination or reopen an earlier input.

mod inputs;
#[cfg(test)]
mod tests;

use crate::{files, shared::Result};
use comsolq_engine::{
    relay::Peer,
    runs::transfer::{self, Transfers},
};
use comsolq_shared::{
    Answer, Call, Request,
    work::{Action, Context, Machine, Measure},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

type Reply<T> = std::result::Result<T, String>;
const COMMAND: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub struct Origin {
    pub machine: String,
    peer: Peer,
    ticket: String,
}

/// Private to this process. A client can supply paths, never its own trusted snapshot.
#[derive(Default)]
pub struct Intake {
    pub origin: Option<Origin>,
    pub snapshot: Option<Box<inputs::Snapshot>>,
}

pub fn needs_snapshot(call: &Call) -> bool {
    matches!(&call.request, Request::Work(req)
        if matches!(req.action, Action::Submit(_) | Action::Measure(Measure::File { .. })))
}

fn project(ctx: &mut Context) -> Result<()> {
    let root = std::path::Path::new(&ctx.project);
    if !root.is_absolute() || !root.is_dir() {
        return Err("Choose an existing project.".into());
    }
    ctx.project = root.canonicalize()?.to_str().ok_or("Invalid project name.")?.into();
    Ok(())
}

pub fn capture(call: &mut Call) -> Result<Intake> {
    if !needs_snapshot(call) {
        return Ok(Intake::default());
    }
    let Request::Work(req) = &mut call.request else { unreachable!() };
    capture_work(req)
}

pub fn capture_work(req: &mut comsolq_shared::work::Request) -> Result<Intake> {
    project(&mut req.context)?;
    let snapshot = inputs::capture(&mut req.action)?;
    Ok(Intake { origin: None, snapshot: Some(Box::new(snapshot)) })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    call: Call,
    ticket: String,
    inputs: Option<inputs::Upload>,
}

enum Grant {
    Fetch(files::Receiving),
    Again(String, Option<Box<inputs::Sent>>),
}

type Pending = HashMap<String, Arc<Mutex<Grant>>>;
static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);

fn context(call: &mut Call) -> Result<&mut Context> {
    match &mut call.request {
        Request::Work(req) => Ok(&mut req.context),
        Request::Undo { context, .. } => Ok(context),
        _ => Err("Send a work command or undo.".into()),
    }
}

pub fn forward(peer: &Peer, transfers: &Transfers, call: Call, intake: Intake) -> Reply<Answer> {
    send(peer, transfers, call, intake).map_err(|e| e.to_string())
}

fn send(peer: &Peer, transfers: &Transfers, mut call: Call, intake: Intake) -> Result<Answer> {
    let ctx = context(&mut call)?;
    if intake.snapshot.is_none() && !ctx.project.is_empty() {
        project(ctx)?;
    }
    let mut id = [0; 32];
    getrandom::fill(&mut id).map_err(|e| e.to_string())?;
    let ticket = format!("{:x}", sha2::Sha256::digest(id));
    let mut sent = None;
    let grant = if let Request::Work(req) = &mut call.request {
        match &mut req.action {
            Action::Fetch { to, replace, .. } => {
                let target = files::Receiving::new(std::mem::take(to), *replace, req.context.dry_run)?;
                Some(Grant::Fetch(target))
            }
            Action::Again { .. } => Some(Grant::Again(req.context.project.clone(), None)),
            Action::Submit(_) | Action::Measure(Measure::File { .. }) => {
                let snapshot = intake.snapshot.ok_or("Missing local inputs.")?;
                sent = Some(inputs::send(transfers, req, *snapshot)?);
                None
            }
            _ => None,
        }
    } else {
        None
    };
    if let Some(grant) = grant {
        PENDING.lock().unwrap().insert(ticket.clone(), Arc::new(Mutex::new(grant)));
    }
    let body =
        serde_json::to_value(Command { call, ticket: ticket.clone(), inputs: sent.as_ref().map(|s| s.upload.clone()) });
    let response = body.map_err(|e| e.to_string()).and_then(|body| peer.call("gateway.ask", body, COMMAND));
    let pending = PENDING.lock().unwrap().remove(&ticket);
    drop(pending);
    Ok(serde_json::from_value(response?)?)
}

pub fn receive(
    peer: &Peer,
    machine: &str,
    method: &str,
    body: Value,
    ask: impl Fn(Call, Intake) -> Reply<Answer>,
) -> Reply<Value> {
    if method != "gateway.ask" {
        return Err("Unknown queue request.".into());
    }
    let Command { mut call, ticket, inputs } = serde_json::from_value(body).map_err(|e| e.to_string())?;
    let ctx = context(&mut call).map_err(|e| e.to_string())?;
    let native = std::mem::take(&mut ctx.project);
    if !native.is_empty() {
        ctx.project = format!("helper:{machine}:{native}");
    }
    // Keep the agent prefix for inbox handoff. A remote thread is never a local wake target.
    if let Some(session) = &mut ctx.session {
        session.push_str(&format!("@helper:{machine}"));
    }
    // The history command carries the exact project root as its --mine filter.
    if let Request::Work(req) = &mut call.request
        && let Action::History { project: Some(filter), .. } = &mut req.action
        && *filter == native
    {
        filter.clone_from(&req.context.project);
    }
    let inputs = match &mut call.request {
        Request::Work(req)
            if matches!(
                req.action,
                Action::Machine(Machine::Edit { folder: Some(_), .. } | Machine::Edit { comsol: Some(_), .. })
            ) =>
        {
            return Err("Set installation and storage paths on the computer with the queue.".into());
        }
        Request::Work(req) if matches!(&req.action, Action::Fetch { to, .. } if !to.is_empty()) => {
            return Err("The destination belongs to the receiving computer.".into());
        }
        Request::Work(req) if matches!(req.action, Action::Submit(_) | Action::Measure(Measure::File { .. })) => {
            if req.context.project.is_empty() {
                return Err("Choose a project.".into());
            }
            let upload = inputs.ok_or("Missing helper inputs.")?;
            Some(Box::new(inputs::receive(peer, &mut req.action, upload).map_err(|e| e.to_string())?))
        }
        _ if inputs.is_some() => return Err("Unexpected file transfer.".into()),
        _ => None,
    };
    let origin = Origin { machine: machine.into(), peer: peer.clone(), ticket };
    Ok(json!(ask(call, Intake { origin: Some(origin), snapshot: inputs })?))
}

impl Origin {
    fn call(&self, method: &str, body: Value) -> Result<Value> {
        Ok(self.peer.call(method, json!({"ticket":self.ticket,"body":body}), COMMAND)?)
    }

    pub fn fetch(
        &self,
        folder: &std::path::Path,
        manifest: transfer::Manifest,
        runs: Value,
        dry: bool,
    ) -> Result<String> {
        let response = self.call("gateway.offer", json!({"manifest":manifest,"runs":runs}))?;
        if !dry {
            let token = response.as_str().ok_or("Missing transfer token.")?;
            transfer::push(&self.peer, token, folder, &manifest)?;
        }
        let dest = self.call("gateway.publish", Value::Null)?;
        Ok(serde_json::from_value(dest)?)
    }
}

pub fn deliver(transfers: &Transfers, method: &str, body: Value) -> Reply<Value> {
    let ticket = body["ticket"].as_str().ok_or("Missing request ticket.")?;
    let grant = PENDING.lock().unwrap().get(ticket).cloned().ok_or("This command has ended.")?;
    let mut grant = grant.lock().unwrap();
    let body = &body["body"];
    match &mut *grant {
        Grant::Fetch(target) => target.deliver(transfers, method, body),
        Grant::Again(project, sent) if method == "gateway.restore" => {
            // The snapshot worker pulls one original at a time, even for a large batch.
            sent.take();
            let file = inputs::restore(transfers, project, body).map_err(|e| e.to_string())?;
            let response = json!(file.upload);
            *sent = Some(Box::new(file));
            Ok(response)
        }
        _ => Err("This command did not request the transfer.".into()),
    }
}
