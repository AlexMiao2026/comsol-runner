#[test]
fn desktop_shares_options_and_reuses_only_unchanged_lists() {
    let state = Example::load().state;
    let mut memory = Memory::default();
    let full = memory.view(&state);
    let mut desktop = memory.desktop(&state);
    let mut cache = Lists::default();
    cache.compact(&mut desktop);
    assert!(!desktop.reuse_lists);
    for (row, original) in desktop.rows.iter().zip(&full.rows) {
        if let Some(group) = row.controls.group {
            assert_eq!(desktop.choices[group as usize], original.controls.fields);
        } else {
            assert_eq!(row.controls.fields, original.controls.fields);
        }
    }
    let mut next = memory.desktop(&state);
    cache.compact(&mut next);
    assert!(next.reuse_lists && next.rows.is_empty());
    let mut changed = memory.desktop(&state);
    changed.rows[0].name.push('!');
    cache.compact(&mut changed);
    assert!(!changed.reuse_lists);
}

#[test]
fn live_readings_reuse_only_stable_rows_and_keep_the_full_schedule() {
    use comsolq_shared::updates::Pulse;
    let before = Example::load().state;
    let mut page = Memory::default();
    let mut cache = Lists::default();
    cache.compact(&mut page.desktop(&before));
    let mut now = before.clone();
    now.now += 2.0;
    now.machines[0].cpu_load = Some(crate::shared::Utilization { at_ms: (now.now * 1000.) as i64, percent: 42. });
    let pulse = Pulse::between(&before, &now).unwrap();
    assert!(cache.unchanged(&before, &pulse));
    let mut update = page.desktop_update(&now, Some(&cache));
    assert!(update.reuse_lists);
    update.reuse_lists = false;
    update.rows.clone_from(&cache.waiting);
    update.finished.clone_from(&cache.finished);
    update.choices.clone_from(&cache.choices);
    assert_eq!(update, page.desktop(&now));

    let mut changed = pulse.clone();
    changed.machines[0].core_limit += 1;
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse.clone();
    changed.now += 86400.;
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse.clone();
    changed.next = Some(Vec::new());
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse;
    changed.jobs.push((0, before.jobs[0].clone()));
    assert!(!cache.unchanged(&before, &changed));
}

#[test]
fn opening_a_run_reveals_only_its_group_and_revisiting_does_not_request_another_scroll() {
    let state = Example::load().state;
    let mut page = Memory::default();
    for action in [QueueIntent::ToggleRunning, QueueIntent::ToggleQueued, QueueIntent::ToggleFinished] {
        page.act(action, &state);
    }
    let folded = page.desktop(&state);
    assert!(folded.running_collapsed && folded.queued_collapsed && folded.collapsed);
    assert!(folded.tick_all.is_none());
    page.act(QueueIntent::TickAll { ticked: true }, &state);
    assert!(page.desktop(&state).bulk.is_none());

    for (id, expected) in
        [("J141", (false, true, true)), ("J143.4", (false, false, true)), ("J142.1", (false, false, false))]
    {
        let before = page.desktop(&state).preview_revision;
        page.act(QueueIntent::Open { id: id.into() }, &state);
        let shown = page.desktop(&state);
        assert_eq!((shown.running_collapsed, shown.queued_collapsed, shown.collapsed), expected);
        assert_ne!(shown.preview_revision, before);
        page.switch_selection(true, None, &state);
        page.switch_selection(false, None, &state);
        let restored = page.desktop(&state);
        assert_eq!(restored.preview_revision, shown.preview_revision);
        assert_eq!(preview(&restored).id, preview(&shown).id);
    }
}
