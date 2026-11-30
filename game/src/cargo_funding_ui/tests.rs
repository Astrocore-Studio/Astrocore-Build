use super::*;

fn state() -> FundingAllocationConsoleState {
    let accounts: BTreeMap<String, i32> = ["Cargo", "Engineering", "Medical"]
        .into_iter()
        .map(|a| (a.to_owned(), 1000))
        .collect();
    FundingAllocationConsoleState {
        primary_account: "Cargo".into(),
        primary_cut: 0.5,
        lockbox_cut: 0.75,
        accounts,
        revenue_distribution: [("Cargo", 0.0), ("Engineering", 0.3), ("Medical", 0.7)]
            .into_iter()
            .map(|(a, v)| (a.to_owned(), v))
            .collect(),
    }
}

#[test]
fn shares_must_change_and_sum_to_one_hundred() {
    let mut world = GameWorld::new();
    let console = world.spawn_empty().id();
    let state = state();
    assert_eq!(
        editable_accounts(&state, false),
        ["Engineering".to_owned(), "Medical".to_owned()]
    );
    assert_eq!(editable_accounts(&state, true).len(), 3);
    let mut menu = fresh(&state, console, false);
    assert_eq!(menu.percents["Engineering"], "30");
    // Ничего не изменено.
    assert_eq!(save_allowed(&menu, &state), (false, 0));
    menu.percents.insert("Engineering".into(), "40".into());
    assert_eq!(save_allowed(&menu, &state), (false, 10));
    menu.percents.insert("Medical".into(), "60".into());
    assert_eq!(save_allowed(&menu, &state), (true, 0));
    // Запертые ящики: в поле — доля карго.
    let mut cut = fresh(&state, console, false);
    cut.lockbox = Some("40".into());
    let sent = message(&cut, &state);
    assert!((sent.lockbox_cut - 0.6).abs() < 1e-9);
    assert_eq!(sent.primary_cut, 0.5);
    assert!(save_allowed(&cut, &state).0);
}

#[test]
fn edits_survive_new_balances_but_not_new_shares() {
    let mut world = GameWorld::new();
    let console = world.spawn_empty().id();
    let mut state = state();
    let mut menu = fresh(&state, console, false);
    menu.percents.insert("Engineering".into(), "45".into());
    state.accounts.insert("Medical".into(), 5000);
    assert_eq!(
        effective(Some(&menu), &state, console, false).percents["Engineering"],
        "45"
    );
    state.revenue_distribution.insert("Engineering".into(), 0.5);
    state.revenue_distribution.insert("Medical".into(), 0.5);
    assert_eq!(
        effective(Some(&menu), &state, console, false).percents["Engineering"],
        "50"
    );
    let other = world.spawn_empty().id();
    assert_eq!(
        effective(Some(&menu), &state, other, false).console,
        Some(other)
    );
}
