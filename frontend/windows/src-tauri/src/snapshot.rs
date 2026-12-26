//! Only compare frames whose omitted fields have exactly the same contents.
use comsolq_pages::{Page, View};
use serde_json::Value;

#[derive(PartialEq)]
enum Base {
    Queue(bool),
    Jobs(Vec<u8>),
    Projects,
}

pub(super) struct Snapshot {
    base: Base,
    pub fields: Value,
}

impl Snapshot {
    pub fn capture(view: &mut View) -> Option<Self> {
        let base = match view.page.as_mut()? {
            Page::Queue(queue)
                if (queue.reuse_lists || (queue.rows.is_empty() && queue.finished.is_empty()))
                    && queue.active.len() <= 32
                    && queue.selected.is_none()
                    && queue.schedule.lanes.iter().map(|lane| lane.clips.len()).sum::<usize>() <= 256 =>
            {
                return Some(Self { base: Base::Queue(queue.reuse_lists), fields: serde_json::to_value(view).ok()? });
            }
            Page::Jobs(jobs) if jobs.rows.len() <= 512 => {
                // Compare the list byte for byte without allocating a JSON object tree for every row.
                let rows = serde_json::to_vec(&jobs.rows).ok()?;
                if rows.len() > 384 * 1024 {
                    return None;
                }
                Base::Jobs(rows)
            }
            Page::Projects(projects)
                if projects.choices.len() <= 256 && projects.selected.as_ref().is_none_or(|p| p.runs.len() <= 256) =>
            {
                Base::Projects
            }
            _ => return None,
        };

        // Restore the complete view even on a serialization error or an unusually large log.
        let rows = match view.page.as_mut()? {
            Page::Jobs(jobs) => std::mem::take(&mut jobs.rows),
            _ => Vec::new(),
        };
        let encoded = serde_json::to_vec(view);
        if let Some(Page::Jobs(jobs)) = &mut view.page {
            jobs.rows = rows;
        }
        let encoded = encoded.ok()?;
        if encoded.len() > 64 * 1024 {
            return None;
        }
        Some(Self { base, fields: serde_json::from_slice(&encoded).ok()? })
    }

    pub fn matches(&self, other: &Self) -> bool {
        self.base == other.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_pages::{Intent, PageName, Screen, Source, Window};
    use std::{sync::mpsc, time::Duration};

    struct Capture(mpsc::Sender<View>);

    impl Screen for Capture {
        fn show(&self, view: View) {
            let _ = self.0.send(view);
        }
    }

    fn example(page: PageName) -> View {
        let (send, receive) = mpsc::channel();
        let window = Window::open(Source::Example, Capture(send));
        window.send(Intent::Show { page });
        loop {
            let view = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            if view.page.is_some() && view.tabs.iter().any(|tab| tab.page == page && tab.choice.picked) {
                return view;
            }
        }
    }

    #[test]
    fn elapsed_time_can_change_without_resending_job_choices() {
        let mut view = example(PageName::Jobs);
        let before = view.clone();
        let first = Snapshot::capture(&mut view).unwrap();
        assert_eq!(view, before);
        let Some(Page::Jobs(jobs)) = &mut view.page else { unreachable!() };
        jobs.selected.as_mut().unwrap().elapsed = "1:12:34".into();
        let later = Snapshot::capture(&mut view).unwrap();
        assert!(first.matches(&later));
        let patch = crate::changes::between(&first.fields, &later.fields).unwrap();
        assert_eq!(patch, serde_json::json!({"page":{"jobs":{"selected":{"elapsed":"1:12:34"}}}}));

        let Some(Page::Jobs(jobs)) = &mut view.page else { unreachable!() };
        jobs.rows[0].status = "Updated".into();
        assert!(!later.matches(&Snapshot::capture(&mut view).unwrap()));
        assert!(!later.matches(&Snapshot::capture(&mut example(PageName::Projects)).unwrap()));
    }

    #[test]
    fn oversized_inspectors_fall_back_to_an_intact_view() {
        let mut view = example(PageName::Jobs);
        let Some(Page::Jobs(jobs)) = &mut view.page else { unreachable!() };
        jobs.find = "x".repeat(65536);
        let full = view.clone();
        assert!(Snapshot::capture(&mut view).is_none());
        assert_eq!(view, full);
    }
}
