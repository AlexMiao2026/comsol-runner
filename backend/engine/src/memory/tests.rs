use super::*;

fn peak(gb: f64, seconds: f64) -> Peak {
    Peak { related: Match::Setup, unknowns: Some(250_000), gpu: false, gb, seconds, reserved_gb: gb + 1., gpu_gb: 0. }
}

#[test]
fn standard_cases_reproduce_the_agent_table() {
    let s = standard("sweep", 500_000).unwrap();
    assert!((s.compact - 17.5).abs() < 0.1);
    assert!((s.thin - 6.9).abs() < 0.1);
    assert!((s.section - 2.5).abs() < 0.1);
    assert!((standard("load", 135_000).unwrap().compact - 2.62).abs() < 0.1);
    assert_eq!(standard("eigen", 555_960).unwrap().compact, 14.16);
    assert!(standard("images", 100).is_none());
    assert!(standard("sweep", 0).is_none());
    assert_eq!(estimate("sweep", Some(500_000), false, &[]).gb, 23);
    assert_eq!(estimate("sweep", None, false, &[]).gb, 16);
}

#[test]
fn highest_peak_median_time_and_separate_gpu_history() {
    let gpu = Peak { gpu: true, gpu_gb: 12., ..peak(2., 10.) };
    let runs = [peak(4., 40.), peak(3., 50.), gpu, Peak { related: Match::Batch, ..peak(25., 500.) }];
    let cpu = estimate("load", None, false, &runs);
    assert_eq!(cpu.gb, 6);
    assert_eq!(cpu.seconds, Some(45.));
    let card = estimate("load", None, true, &runs);
    assert_eq!(card.gb, 3);
    assert_eq!(card.seconds, Some(10.));
    assert!((card.gpu_gb - 15.6).abs() < 0.001);
    assert!((card.commit_gb - 3.9).abs() < 0.001);
}

#[test]
fn nearest_script_then_similar_study_then_standard_cases() {
    let script = Peak { related: Match::Script, ..peak(10., 100.) };
    let other = Peak { related: Match::Study, ..peak(20., 300.) };
    let runs = [script, other];
    let one = estimate("load", Some(500_000), false, &runs);
    assert_eq!(one.gb, 29);
    assert_eq!(one.seconds, None);
    assert_eq!(estimate("load", Some(125_000), false, &runs).gb, 7);
    assert_eq!(estimate("load", Some(250_000), false, &runs[1..]).gb, 26);
    assert_eq!(estimate("load", Some(500_000), false, &runs[1..]).gb, estimate("load", Some(500_000), false, &[]).gb);
}

#[test]
fn request_replaces_a_guess_only_when_observed() {
    let mut watch = RequestWatch::default();
    assert_eq!(watch.sample(0., 1., 1.), None);
    assert_eq!(watch.sample(0.5, 2., 1.), None);
    assert_eq!(watch.sample(1.5, 4., 1.), None);
    assert_eq!(watch.sample(2., 8., 2.), None);
    assert_eq!(watch.sample(2.75, 9., 2.), None);
    assert_eq!(watch.sample(3., 9.8, 2.), Some(9.8));
    assert_eq!(watch.sample(4., 10., 4.), None);
}

#[test]
fn stop_threshold_uses_strict_whole_machine_ram_comparison() {
    let mut levels = comsolq_shared::settings::Thresholds::default();
    assert_eq!(levels.pressure(57600., 64000.), Pressure::Normal);
    assert_eq!(levels.pressure(57601., 64000.), Pressure::Hold);
    assert_eq!(levels.pressure(62080., 64000.), Pressure::Freeze);
    assert_eq!(levels.pressure(62081., 64000.), Pressure::Stop);
    levels.memory_stop_percent = 100;
    assert_eq!(levels.pressure(64000., 64000.), Pressure::Freeze);
}

#[test]
fn pressure_levels_and_retry_limits() {
    assert_eq!(pressure(10., 100.), Pressure::Normal);
    assert_eq!(pressure(9.99, 100.), Pressure::Hold);
    assert_eq!(pressure(5., 100.), Pressure::Hold);
    assert_eq!(pressure(4.99, 100.), Pressure::Freeze);
    assert_eq!(pressure(3., 100.), Pressure::Freeze);
    assert_eq!(pressure(2.99, 100.), Pressure::Stop);
    assert_eq!(pressure(2., 100.), Pressure::Stop);
    assert_eq!(after_out_of_memory(5, false), Some(8));
    assert_eq!(after_out_of_memory(8, true), None);
}

#[test]
fn stable_and_variable_peaks_use_independent_upper_bounds() {
    let mut history = vec![peak(1.38, 30.), peak(1.4, 32.), peak(1.42, 29.)];
    history[0].reserved_gb = 6.5;
    let small = estimate("load", None, false, &history);
    assert_eq!(small.gb, 2);
    assert_eq!(small.commit_mb(4, Some(6656)), 8653);
    history.push(peak(8.4, 40.));
    let varied = estimate("load", None, false, &history);
    assert_eq!(varied.gb, 11);
    assert!(history.iter().all(|r| r.gb * 1.3 <= f64::from(varied.gb)));
}

#[test]
fn observed_high_variance_sweeps_cover_the_next_run() {
    // Prior completed parameter trials, then the next observed peak on the same device (MiB).
    for (prior, next) in [
        (&[2457][..], 4622),
        (&[1490, 689, 3141, 627], 3091),
        (&[4622, 4906, 2427, 2263, 2214, 2647, 2379, 2552], 3919),
        (&[2000, 2909, 1039, 2085, 1046, 2264], 2963),
    ] {
        let history: Vec<_> =
            prior.iter().map(|&mb| Peak { related: Match::PythonTrial, ..peak(f64::from(mb) / 1024., 20.) }).collect();
        let booking = estimate("sweep", None, false, &history);
        assert!(booking.gb * 1024 >= next, "{next} MiB exceeded {} GiB", booking.gb);
    }
}
