//! Observe the actual Queue view model while the test engine stops a worker.
use comsolq_pages::queue::{Look, QueueIntent};
use comsolq_pages::shared::Tone;
use comsolq_pages::{Intent, Page, Screen, Source, View, Window};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, fs};

struct Display(mpsc::Sender<View>);

impl Screen for Display {
    fn show(&self, view: View) {
        let _ = self.0.send(view);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let home = comsolq_shared::connection::home();
    let temp = env::temp_dir().canonicalize()?;
    if env::var("COMSOLQ_LAB")? != "replay" || !home.canonicalize()?.starts_with(temp) || !home.ends_with("q") {
        return Err("Only available in an isolated replay queue.".into());
    }
    let id = env::args().nth(1).ok_or("Give the job ID.")?;
    let (send, views) = mpsc::channel();
    let window = Window::open(Source::Engine { home: home.clone() }, Display(send));
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut opened = false;
    loop {
        let view = views.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
        let Some(Page::Queue(page)) = &view.page else { continue };
        if !opened && page.schedule.lanes.iter().flat_map(|l| &l.clips).any(|clip| clip.job == id) {
            window.send(Intent::Queue(QueueIntent::Open { id: id.clone() }));
            opened = true;
        }
        if page.selected.as_ref().is_some_and(|r| r.id == id && r.look == Look::Running && r.detail.is_some()) {
            fs::write(home.join("watching"), &id)?;
        }
        if let Some(row) = page.finished.iter().find(|row| row.id == id && row.look == Look::Failed)
            && let Some(facts) = row.detail.as_ref().and_then(|d| d.facts.as_ref())
            && let Some(remark) = &facts.remark
            && remark.tone == Tone::Bad
        {
            println!("{}", serde_json::to_string(row)?);
            return Ok(());
        }
    }
}
