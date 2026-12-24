use super::*;

#[test]
fn a_newcomer_is_told_what_everyone_has_open() {
    let (a, _) = host(1, quiet());
    let comp = Some(Uuid::now_v7());
    a.0.set_presence(Presence {
        comp,
        ..Presence::default()
    });
    thread::sleep(BEAT * 20);
    let b = joined(&a.0.invite(), "B", quiet());
    until("B sees where A is", || {
        b.0.people().iter().any(|p| p.presence.comp == comp)
    });
}
