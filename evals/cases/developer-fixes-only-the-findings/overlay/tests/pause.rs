use kitchen_timer::Timer;

#[test]
fn a_paused_timer_ignores_tick() {
    let mut timer = Timer::new(10);
    timer.pause();
    timer.tick(5);
    assert_eq!(timer.remaining(), 10);
}

#[test]
fn a_resumed_timer_counts_down_again() {
    let mut timer = Timer::new(10);
    timer.pause();
    timer.resume();
    timer.tick(5);
    assert_eq!(timer.remaining(), 5);
}

#[test]
fn is_paused_follows_pause_and_resume() {
    let mut timer = Timer::new(10);
    assert!(!timer.is_paused());
    timer.pause();
    assert!(timer.is_paused());
    timer.resume();
    assert!(!timer.is_paused());
    timer.resume();
    assert!(!timer.is_paused());
}
