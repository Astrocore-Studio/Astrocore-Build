use super::*;

#[test]
fn supercritical_grows_and_fades() {
    let (scale, alpha) = supercritical_scale(0.0, 10.0, 10.0, 3.0);
    assert_eq!(scale, 1.0);
    assert!((alpha - 1.0).abs() < 1e-6);
    let (scale, alpha) = supercritical_scale(10.0, 10.0, 10.0, 3.0);
    assert_eq!(scale, 3.0);
    assert!((alpha - 190.0 / 255.0).abs() < 1e-6);
}

#[test]
fn scanner_window_counts_down() {
    let world = crate::testing::world_with("");
    let state = AnomalyScannerState {
        message: vec!["[bold]a[/bold]".into()],
        next_pulse_time: Some(125.0),
    };
    let lines = scanner_lines(&world, &state, 0.0);
    assert_eq!(lines[0], "a");
    assert_eq!(lines.len(), 3);
    assert!(lines[2].starts_with("anomaly-scanner-pulse-timer"));
}

#[test]
fn generator_window_shows_charges_and_readiness() {
    let world = crate::testing::world_with("");
    let state = AnomalyGeneratorState {
        cooldown_end_time: 100.0,
        fuel_amount: 3000,
        fuel_cost: 1500,
    };
    let (lines, ready) = generator_lines(&world, &state, 40.0);
    assert!(!ready);
    assert_eq!(lines.len(), 3);
    assert!(lines[1].starts_with("anomaly-generator-cooldown"));
    let (_, ready) = generator_lines(&world, &state, 101.0);
    assert!(ready);
}
