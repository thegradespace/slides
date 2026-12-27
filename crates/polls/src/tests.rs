use serde_json::json;

use crate::*;

fn spec(options: &[&str]) -> Spec {
    Spec { question: "Which process wears the bed away?".into(), options: options.iter().map(|o| (*o).to_owned()).collect(), correct: None }
}

#[test]
fn only_a_safe_server_address_is_used() {
    assert_eq!(base_address("vote.example.org"), Ok("https://vote.example.org".into()));
    assert_eq!(base_address("  https://vote.example.org/ "), Ok("https://vote.example.org".into()));
    assert_eq!(base_address("HTTPS://vote.example.org:8443/polls"), Ok("https://vote.example.org:8443/polls".into()));
    assert_eq!(base_address("http://127.0.0.1:8787"), Ok("http://127.0.0.1:8787".into()), "a server being tried on this computer");
    assert_eq!(base_address("http://localhost:8787/"), Ok("http://localhost:8787".into()));
    assert_eq!(base_address(""), Err(Error::NoServer));
    assert_eq!(base_address("   "), Err(Error::NoServer));
    for bad in [
        "http://vote.example.org",
        "ftp://vote.example.org",
        "https://user:secret@vote.example.org",
        "https://vote.example.org/?next=https://evil.example",
        "https://vote.example.org/#x",
        "https://",
        "https:",
        "https:///path",
        "vote.example.org:port",
        "https://[::2]",
        "vote example.org",
        "http://localhost.evil.example",
        "http://127.0.0.1.evil.example:80",
    ] {
        assert!(matches!(base_address(bad), Err(Error::BadAddress(_))), "{bad} -> {:?}", base_address(bad));
    }
}

#[test]
fn the_join_address_and_what_the_slide_shows() {
    let base = base_address("vote.example.org").unwrap();
    assert_eq!(join_address(&base, "ABC234"), "https://vote.example.org/j/ABC234");
    assert_eq!(shown_address(&base), "vote.example.org");
}

#[test]
fn a_slide_that_cannot_be_a_poll_says_why() {
    assert_eq!(spec(&["Abrasion", "Deposition"]).problem(), None);
    assert!(spec(&["Only one"]).problem().unwrap().contains("at least two answers"));
    assert!(spec(&["1", "2", "3", "4", "5", "6", "7"]).problem().unwrap().contains("at most 6"));
    assert!(Spec { question: "  ".into(), ..spec(&["a", "b"]) }.problem().unwrap().contains("needs a question"));
    assert!(Spec { correct: Some(2), ..spec(&["a", "b"]) }.problem().unwrap().contains("right answer"));
    assert!(spec(&["a", &"b".repeat(81)]).problem().unwrap().contains("longer than 80"));
}

#[test]
fn the_tally_gives_each_answers_share() {
    let tally = Tally { open: true, counts: vec![3, 1, 0], voters: 4, ..Tally::default() };
    assert_eq!(tally.shares(), [0.75, 0.25, 0.0]);
    assert_eq!(Tally::default().shares(), Vec::<f32>::new());
    assert_eq!(Tally { counts: vec![0, 0], ..Tally::default() }.shares(), [0.0, 0.0], "no votes yet is not a division by zero");
}

#[test]
fn the_join_address_becomes_a_qr_code_a_phone_can_read() {
    let squares = qr("https://vote.example.org/j/ABC234").unwrap();
    assert!(squares.len() >= 21 && squares.iter().all(|row| row.len() == squares.len()), "a square grid");
    // The three finder patterns: a dark 7-square box in each corner but the bottom right.
    let n = squares.len();
    for (r, c) in [(0, 0), (0, n - 7), (n - 7, 0)] {
        assert!((0..7).all(|k| squares[r][c + k] && squares[r + 6][c + k] && squares[r + k][c] && squares[r + k][c + 6]), "finder at {r},{c}");
        assert!(squares[r + 3][c + 3] && !squares[r + 1][c + 1], "its dark centre and light ring");
    }
    assert!(!(0..7).all(|k| squares[n - 7][n - 7 + k]), "no finder in the bottom right");
}

#[test]
fn the_token_is_never_printed() {
    let live = Live { code: "ABC234".into(), token: "secret-token-value".into() };
    assert!(!format!("{live:?}").contains("secret-token-value"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_refusal_carries_the_servers_reason_and_anything_else_is_a_bad_reply() {
    use crate::live::reply;
    assert_eq!(reply(200, json!({"code": "ABC234"})), Ok(json!({"code": "ABC234"})));
    assert_eq!(reply(409, json!({"error": "voting has closed"})), Err(Error::Refused("voting has closed".into())));
    assert_eq!(reply(502, serde_json::Value::Null), Err(Error::BadReply), "something else answered at that address");
    assert_eq!(reply(404, json!({"error": "no poll has that code"})), Err(Error::Gone));
    assert_eq!(reply(410, json!({"error": "this poll has ended", "kind": "ended"})), Err(Error::Ended));
    let Err(Error::Refused(why)) = reply(400, json!({"error": "x".repeat(5000)})) else { panic!() };
    assert_eq!(why.len(), 120, "a long reason is cut");
}

/// The real client against a real Gradespace Polls server:
/// `GS_POLLS_URL=http://127.0.0.1:8787 cargo test -p deckcraft-polls -- --ignored`.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore]
fn a_poll_runs_against_a_real_server() {
    use crate::live::Http;
    let Ok(url) = std::env::var("GS_POLLS_URL") else { return };
    let base = base_address(&url).unwrap();
    let spec = Spec { correct: Some(0), ..spec(&["Abrasion", "Deposition", "Transport"]) };
    let live = Http.create(&base, &spec, true).unwrap();
    assert_eq!(live.code.len(), 6);
    assert_eq!(Http.tally(&base, &live).unwrap(), Tally { open: true, counts: vec![0, 0, 0], round: 1, present: Some(0), ..Tally::default() });
    // Three phones answer; one changes its mind.
    let phone = |voter: &str, option: usize| {
        let named = crate::live::agent()
            .post(format!("{base}/api/polls/{}/name", live.code))
            .send_json(json!({"voter": voter, "name": voter[5..8].to_uppercase()}))
            .map(|r| r.status().as_u16());
        assert_eq!(named.ok(), Some(200), "name for {voter}");
        let status = crate::live::agent()
            .post(format!("{base}/api/polls/{}/vote", live.code))
            .send_json(json!({"voter": voter, "option": option}))
            .map(|r| r.status().as_u16());
        assert_eq!(status.ok(), Some(200), "vote by {voter}");
    };
    phone("phoneaaaaaaaaaaaaaaaa", 0);
    phone("phonebbbbbbbbbbbbbbbb", 2);
    phone("phonecccccccccccccccc", 1);
    phone("phonecccccccccccccccc", 0);
    let tally = Http.tally(&base, &live).unwrap();
    assert_eq!((tally.counts.clone(), tally.voters, tally.open), (vec![2, 0, 1], 3, true));
    // Someone without the presenter's token is refused the count and cannot close the poll.
    let stranger = Live { code: live.code.clone(), token: "x".repeat(32) };
    assert!(matches!(Http.tally(&base, &stranger), Err(Error::Refused(_))));
    assert!(matches!(Http.close(&base, &stranger, true), Err(Error::Refused(_))));
    Http.close(&base, &live, true).unwrap();
    let tally = Http.tally(&base, &live).unwrap();
    assert_eq!((tally.open, tally.revealed, tally.counts.clone()), (false, true, vec![2, 0, 1]));
    // The two on the right answer have a point each; names level on points are in name order.
    let board = |tally: &Tally| tally.scores.iter().map(|s| (s.name.clone(), s.points)).collect::<Vec<_>>();
    assert_eq!((tally.players, board(&tally)), (3, vec![("AAA".to_owned(), 1), ("CCC".to_owned(), 1), ("BBB".to_owned(), 0)]));
    // The next slide's question goes in under the same code, and the points carry over.
    let second = Spec { question: "2 + 2?".into(), options: vec!["3".into(), "4".into()], correct: Some(1) };
    assert_eq!(Http.next(&base, &live, &second).unwrap(), 2);
    assert!(matches!(Http.next(&base, &stranger, &second), Err(Error::Refused(_))));
    phone("phonebbbbbbbbbbbbbbbb", 1);
    Http.close(&base, &live, true).unwrap();
    let tally = Http.tally(&base, &live).unwrap();
    assert_eq!((tally.round, tally.counts.clone()), (2, vec![0, 1]));
    assert_eq!(board(&tally), vec![("AAA".to_owned(), 1), ("BBB".to_owned(), 1), ("CCC".to_owned(), 1)]);
    assert_eq!(tally.everyone, tally.scores, "every player comes back too, for the results this computer keeps");
    Http.end(&base, &live).unwrap();
    assert_eq!(Http.tally(&base, &live), Err(Error::Ended), "the server has forgotten the poll");
}

/// After a restart the server knows nothing; this computer puts the poll back under its code.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore]
fn a_lost_poll_is_put_back_on_a_real_server() {
    use crate::live::Http;
    let Ok(url) = std::env::var("GS_POLLS_URL") else { return };
    let base = base_address(&url).unwrap();
    let spec = Spec { correct: Some(0), ..spec(&["Abrasion", "Deposition"]) };
    // Taken from a poll that ended, with its last sign changed, so that no server knows it.
    let made = Http.create(&base, &spec, true).unwrap();
    let last = if made.code.ends_with('A') { 'B' } else { 'A' };
    let lost = Live { code: format!("{}{last}", &made.code[..5]), token: made.token.clone() };
    assert_eq!(Http.tally(&base, &lost), Err(Error::Gone));
    let carry = [Score { name: "Ada".into(), points: 3 }];
    let back = Http.resume(&base, &lost, &spec, true, 4, &carry).unwrap();
    assert_eq!(back, lost, "the same code, so nobody has to join again");
    let tally = Http.tally(&base, &back).unwrap();
    assert_eq!((tally.round, tally.open, tally.counts), (4, true, vec![0, 0]));
    Http.unname(&base, &back, "Ada").unwrap();
    Http.end(&base, &back).unwrap();
    assert_eq!(Http.tally(&base, &back), Err(Error::Ended));
    Http.end(&base, &made).unwrap();
}
