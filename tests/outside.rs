//! Other programs as players.
#![cfg(unix)]

use charleston::arena::duel;
use charleston::card::Card;
use charleston::policy::Policy;

fn against(command: &str, threads: usize) -> f64 {
    let c = Card::load("b").unwrap();
    duel(&c, &Policy::expert(), &Policy::parse(command).unwrap(), 6, 1, threads, false).edge()
}

#[test]
fn a_program_can_play_and_the_games_do_not_depend_on_the_threads() {
    let one = against("run:sh tests/first.sh", 1);
    assert!(one > 0.0);
    assert_eq!(one, against("run:sh tests/first.sh", 3));
}

#[test]
#[should_panic(expected = "gave an illegal answer")]
fn an_answer_that_breaks_the_rules_stops_the_run() {
    against("run:cat", 1);
}

#[test]
#[should_panic(expected = "stopped without answering")]
fn a_program_that_quits_stops_the_run() {
    against("run:true", 1);
}
