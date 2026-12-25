use std::sync::Mutex;

use super::*;

/// Answers with canned text and draws a fixed picture, remembering what it was asked.
#[derive(Default)]
struct Fake {
    replies: Mutex<Vec<String>>,
    prompts: Mutex<Vec<Prompt>>,
    pictures: Mutex<Vec<(String, u32, u32)>>,
}

impl Fake {
    fn answering(replies: &[&str]) -> Self {
        Self { replies: Mutex::new(replies.iter().rev().map(|s| (*s).to_owned()).collect()), ..Self::default() }
    }
}

impl Transport for Fake {
    fn send(&self, _: Provider, _: &Secret, prompt: &Prompt) -> Result<String, Error> {
        self.prompts.lock().unwrap().push(prompt.clone());
        self.replies.lock().unwrap().pop().ok_or(Error::Network("no reply left".into()))
    }

    fn picture(&self, _: &Secret, description: &str, width: u32, height: u32) -> Result<Vec<u8>, Error> {
        self.pictures.lock().unwrap().push((description.to_owned(), width, height));
        Ok(b"\x89PNG fake".to_vec())
    }
}

fn key() -> Secret {
    Secret::new("sk-test-0000000000000000")
}

fn rules(pictures: bool) -> Rules {
    Rules::new(pictures, (960.0, 540.0))
}

fn look(pictures: bool) -> Look {
    Look { pictures, theme_colors: vec![], size: (960.0, 540.0), answers: vec![] }
}

fn brief(slides: usize, pictures: bool) -> Brief {
    Brief {
        request: "A talk for Year 9 on the northern lights".into(),
        slides,
        pictures,
        theme_colors: vec!["#0B1F3A".into()],
        size: (960.0, 540.0),
        answers: vec![],
    }
}

#[test]
fn without_a_key_nothing_is_sent() {
    let fake = Fake::answering(&["<outline>A</outline>"]);
    assert_eq!(outline(&fake, None, &brief(3, false)), Err(Error::NoKey));
    assert_eq!(outline(&fake, Some(&Secret::new("  ")), &brief(3, false)), Err(Error::NoKey));
    assert!(fake.prompts.lock().unwrap().is_empty());
}

#[test]
fn an_outline_loses_its_list_marks_but_keeps_numbers_in_titles() {
    let fake = Fake::answering(&["Here you go.\n<outline>\n1. The sky at night\n- 2026 was a peak year\n* Why the lights move\n\n</outline>"]);
    let got = outline(&fake, Some(&key()), &brief(3, false)).unwrap();
    assert_eq!(got, ["The sky at night", "2026 was a peak year", "Why the lights move"]);
    let prompt = &fake.prompts.lock().unwrap()[0];
    assert!(prompt.user.contains("<request>A talk for Year 9"));
    assert!(prompt.user.contains("3 slides"));
}

#[test]
fn a_reply_without_tags_is_refused() {
    let fake = Fake::answering(&["The sky at night\nWhy the lights move"]);
    assert!(matches!(outline(&fake, Some(&key()), &brief(2, false)), Err(Error::BadReply(_))));
}

const TWO: &str = r##"<slides>{"slides": [
  {"layout": "title", "title": "The northern lights", "body": ["What makes the sky glow"], "notes": "Welcome.",
   "background": {"picture": "Green aurora over a snowy forest at night"}},
  {"layout": "titleAndContent", "title": "The Sun sends the particles", "body": "Solar wind\nEarth's magnetic field",
   "background": {"gradient": ["#0b1f3a", "#1E5AA8"], "angle": 135}}
]}</slides>"##;

#[test]
fn slides_are_read_with_their_backgrounds() {
    let fake = Fake::answering(&[TWO]);
    let outline = vec!["The northern lights".to_owned(), "The Sun sends the particles".to_owned()];
    let got = slides(&fake, Some(&key()), &brief(2, true), &outline).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].layout.as_deref(), Some("title"));
    assert_eq!(got[0].background, Some(Background::Picture("Green aurora over a snowy forest at night".into())));
    assert_eq!(got[1].body, ["Solar wind", "Earth's magnetic field"]);
    assert_eq!(got[1].background, Some(Background::Gradient { from: "#0B1F3A".into(), to: "#1E5AA8".into(), angle: 135 }));
    let prompt = &fake.prompts.lock().unwrap()[0];
    assert!(prompt.system.contains("picture"), "pictures are offered when asked for");
    assert!(prompt.system.contains("#0B1F3A"), "the theme colours are passed on");
}

#[test]
fn pictures_nobody_asked_for_are_left_out() {
    let got = reply::slides(TWO, 2, rules(false)).unwrap();
    assert_eq!(got[0].background, None);
    assert!(!prompt::slides(&brief(2, false), &["a".into(), "b".into()]).system.contains("\"picture\""));
}

#[test]
fn the_wrong_number_of_slides_or_a_missing_title_is_refused() {
    assert!(matches!(reply::slides(TWO, 3, rules(true)), Err(Error::BadReply(_))));
    let untitled = r#"<slides>{"slides": [{"title": "  ", "body": []}]}</slides>"#;
    assert!(matches!(reply::slides(untitled, 1, rules(true)), Err(Error::BadReply(_))));
    let broken = r#"<slides>{"slides": [</slides>"#;
    assert!(matches!(reply::slides(broken, 1, rules(true)), Err(Error::BadReply(_))));
}

#[test]
fn bad_colours_and_unknown_layouts_are_dropped() {
    let text = r#"<slides>[{"layout": "fancy", "title": "T", "background": {"color": "blue"}}]</slides>"#;
    let got = reply::slides(text, 1, rules(true)).unwrap();
    assert_eq!(got[0].layout, None);
    assert_eq!(got[0].background, None);
}

#[test]
fn an_edit_shows_the_slide_and_returns_one() {
    let current = SlideSpec { title: "Old title".into(), body: vec!["one".into()], ..SlideSpec::default() };
    let fake =
        Fake::answering(&[r##"<slides>{"slides": [{"title": "New title", "body": ["one", "two"], "background": {"color": "#112233"}}]}</slides>"##]);
    let got = edit(&fake, Some(&key()), &current, "Add a second point and darken it", &look(false)).unwrap();
    assert_eq!(got.title, "New title");
    assert_eq!(got.background, Some(Background::Color("#112233".into())));
    let prompt = &fake.prompts.lock().unwrap()[0];
    assert!(prompt.user.contains("Old title") && prompt.user.contains("<instruction>Add a second point"));
}

#[test]
fn pictures_are_drawn_only_for_slides_that_want_one() {
    let fake = Fake::default();
    let mut specs = reply::slides(TWO, 2, rules(true)).unwrap();
    let mut heard = vec![];
    draw_pictures(&fake, Some(&key()), &mut specs, (1536, 864), |d, of| heard.push((d, of))).unwrap();
    assert_eq!(heard, [(1, 1)]);
    assert!(matches!(specs[0].background, Some(Background::Drawn(_))));
    assert!(matches!(specs[1].background, Some(Background::Gradient { .. })));
    assert_eq!(fake.pictures.lock().unwrap()[0].1, 1536);
}

#[test]
fn pictures_need_the_openai_key() {
    let mut specs = reply::slides(TWO, 2, rules(true)).unwrap();
    assert_eq!(draw_pictures(&Fake::default(), None, &mut specs, (1536, 864), |_, _| {}), Err(Error::NoKey));
    // No pictures, no key needed.
    let mut plain = reply::slides(TWO, 2, rules(false)).unwrap();
    assert_eq!(draw_pictures(&Fake::default(), None, &mut plain, (1536, 864), |_, _| {}), Ok(()));
}

#[test]
fn a_drawn_slide_goes_to_assistant_apply_as_base64() {
    let spec = SlideSpec { title: "T".into(), background: Some(Background::Drawn(vec![1, 2, 3])), ..SlideSpec::default() };
    let v = spec.to_apply(|b| format!("b64:{}", b.len()));
    assert_eq!(v["background"]["picture"], "b64:3");
    let undrawn = SlideSpec { title: "T".into(), background: Some(Background::Picture("x".into())), ..SlideSpec::default() };
    assert!(undrawn.to_apply(|_| String::new()).get("background").is_none());
}

#[test]
fn picture_sizes_follow_the_slide_and_openais_rules() {
    for (w, h) in [(16.0, 9.0), (4.0, 3.0), (1.0, 1.0), (10.0, 1.0), (0.0, 0.0)] {
        let (pw, ph) = picture_size(w, h);
        assert_eq!(pw % 16, 0);
        assert_eq!(ph % 16, 0);
        let px = pw as u64 * ph as u64;
        assert!((655_360..=8_294_400).contains(&px), "{pw}x{ph}");
        let r = pw as f64 / ph as f64;
        assert!((1.0 / 3.0..=3.0).contains(&r), "{pw}x{ph}");
    }
    assert_eq!(picture_size(16.0, 9.0), (1536, 864));
}

#[test]
fn a_secret_is_never_printed() {
    assert_eq!(format!("{:?}", key()), "Secret(…)");
}

#[cfg(not(target_arch = "wasm32"))]
mod live_replies {
    use super::super::live::{picture_body, picture_reply};
    use super::*;
    use serde_json::json;

    #[test]
    fn the_picture_request_names_the_model_size_and_quality() {
        let body = picture_body("A calm lake", 1536, 864);
        assert_eq!(body["model"], live::IMAGE_MODEL);
        assert_eq!(body["size"], "1536x864");
        assert_eq!(body["quality"], "medium");
        assert!(body["prompt"].as_str().unwrap().ends_with("A calm lake"));
    }

    #[test]
    fn picture_replies_are_read_or_explained() {
        // "\x89PNG\r\n\x1a\n" in base64.
        let ok = json!({"data": [{"b64_json": "iVBORw0KGgo="}]});
        assert_eq!(picture_reply(200, &ok).unwrap()[..4], [0x89, b'P', b'N', b'G']);
        assert_eq!(picture_reply(401, &json!({})), Err(Error::Unauthorised));
        assert_eq!(picture_reply(429, &json!({})), Err(Error::RateLimited));
        assert_eq!(picture_reply(400, &json!({"error": {"code": "moderation_blocked"}})), Err(Error::Refused));
        assert!(matches!(picture_reply(200, &json!({"data": []})), Err(Error::BadReply(_))));
        assert!(matches!(picture_reply(200, &json!({"data": [{"b64_json": "%%%"}]})), Err(Error::BadReply(_))));
    }
}

/// Items come back placed inside the slide, unknown kinds and pictures-when-off left out, and a
/// table's rows made even.
#[test]
fn items_are_read_and_kept_on_the_slide() {
    let text = r##"<slides>{"slides": [{"title": "Sales", "items": [
        {"kind": "chart", "rect": [900, -20, 400, 300], "type": "radar", "title": "By term", "categories": ["A", "B"], "series": [{"name": "S", "values": [1, 2]}]},
        {"kind": "table", "rect": [10, 10, 300, 100], "rows": [["Term", "Pupils"], ["Autumn"]]},
        {"kind": "shape", "preset": "roundRect", "rect": [10, 400, 100, 50], "text": "Start", "fill": "#2f6bff"},
        {"kind": "picture", "rect": [0, 0, 100, 100], "picture": "a forest"},
        {"kind": "confetti", "rect": [0, 0, 10, 10]},
        {"kind": "chart", "rect": [0, 0, 100, 100], "categories": [], "series": []}
    ]}]}</slides>"##;
    let got = reply::slides(text, 1, rules(false)).unwrap().remove(0);
    assert_eq!(got.items.len(), 3, "{:?}", got.items);
    match &got.items[0] {
        Item::Chart { rect, kind, .. } => {
            assert_eq!(kind, "column", "an unknown chart type becomes a column chart");
            assert_eq!(*rect, [560.0, 0.0, 400.0, 300.0], "moved back onto the slide");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        got.items[1],
        Item::Table { rect: [10.0, 10.0, 300.0, 100.0], rows: vec![vec!["Term".into(), "Pupils".into()], vec!["Autumn".into(), String::new()]] }
    );
    assert!(matches!(&got.items[2], Item::Shape { fill: Some(f), .. } if f == "#2F6BFF"));
    let with_pictures = reply::slides(text, 1, rules(true)).unwrap().remove(0);
    assert!(with_pictures.items.iter().any(|i| matches!(i, Item::Picture { .. })));
}

/// An edit can only remove what is on the slide, and only what changed is applied.
#[test]
fn an_edit_removes_only_known_items_and_applies_only_changes() {
    let fake = Fake::answering(&[r##"<slides>{"slides": [{"title": "Old title", "body": ["one"], "remove": [7, 99]}]}</slides>"##]);
    let current = SlideSpec {
        title: "Old title".into(),
        body: vec!["one".into()],
        existing: vec![Existing { id: 7, kind: "picture".into(), rect: [0.0, 0.0, 10.0, 10.0], text: String::new() }],
        ..SlideSpec::default()
    };
    let got = edit(&fake, Some(&key()), &current, "Take the photo off", &look(false)).unwrap();
    assert_eq!(got.remove, [7]);
    let prompt = &fake.prompts.lock().unwrap()[0];
    assert!(prompt.user.contains("\"other\""), "Claude is told what else is on the slide");
    let applied = got.changes_from(&current, |_| String::new());
    assert_eq!(applied, serde_json::json!({"remove": [7]}), "unchanged text is not rewritten");
}

/// The whole presentation: only changed slides come back, numbered as sent; a number that was
/// not sent is refused.
#[test]
fn a_whole_presentation_change_returns_only_what_changes() {
    let deck: Vec<(usize, SlideSpec)> =
        (0..3).map(|i| (i, SlideSpec { title: format!("Slide {i}"), body: vec!["long words here".into()], ..SlideSpec::default() })).collect();
    let fake = Fake::answering(&[r##"<slides>{"slides": [
        {"number": 3, "title": "Slide 2", "body": ["short"]},
        {"number": 1, "title": "Slide 0", "body": ["long words here"]}
    ]}</slides>"##]);
    let got = revise(&fake, Some(&key()), &deck, "Shorter bullets", &look(false)).unwrap();
    assert_eq!(got.len(), 1, "the unchanged slide 1 is dropped: {got:?}");
    assert_eq!((got[0].0, got[0].1.body.as_slice()), (2, ["short".to_owned()].as_slice()));
    let prompt = &fake.prompts.lock().unwrap()[0];
    assert!(prompt.user.contains("<presentation>") && prompt.user.contains("\"number\":3"));
    let bad = Fake::answering(&[r##"<slides>{"slides": [{"number": 9, "title": "X"}]}</slides>"##]);
    assert!(matches!(revise(&bad, Some(&key()), &deck, "x", &look(false)), Err(Error::BadReply(_))));
}

/// A picture item is drawn at its own box's shape.
#[test]
fn picture_items_are_drawn_at_their_shape() {
    let fake = Fake::default();
    let mut specs = vec![SlideSpec {
        title: "T".into(),
        items: vec![Item::Picture { rect: [0.0, 0.0, 300.0, 300.0], description: "a fox".into() }],
        ..SlideSpec::default()
    }];
    draw_pictures(&fake, Some(&key()), &mut specs, (1536, 864), |_, _| {}).unwrap();
    assert!(matches!(specs[0].items[0], Item::Drawn { .. }));
    let (_, w, h) = fake.pictures.lock().unwrap()[0].clone();
    assert_eq!(w, h, "square box, square picture");
}

/// A design comes through whole: colours, places, panels behind the words, and how added text looks.
#[test]
fn a_slide_design_is_read_and_handed_on() {
    let text = r##"<slides>{"slides": [{"title": "Sales", "body": ["Up"], "background": {"color": "#0b1530"}, "titleColor": "#ffd166", "textColor": "white",
        "titleRect": [60, 40, 500, 80], "bodyRect": [60, 140, 2000, 300],
        "items": [{"kind": "shape", "rect": [0, 0, 24, 540], "fill": "#ffd166", "fillTo": "#ff8a00", "angle": 90, "behind": true},
                  {"kind": "text", "rect": [600, 400, 300, 60], "text": "42%", "color": "#FFFFFF", "size": 900, "bold": true, "align": "sideways"}]}]}</slides>"##;
    let got = reply::slides(text, 1, rules(false)).unwrap().remove(0);
    assert_eq!((got.title_color.as_deref(), got.text_color.as_deref()), (Some("#FFD166"), None), "a colour that is not #RRGGBB is left out");
    assert_eq!(got.body_rect, Some([0.0, 140.0, 960.0, 300.0]), "kept on the slide");
    let v = got.to_apply(|_| String::new());
    assert_eq!(v["titleRect"], serde_json::json!([60.0, 40.0, 500.0, 80.0]));
    assert_eq!((&v["items"][0]["behind"], &v["items"][0]["fillTo"]), (&serde_json::json!(true), &serde_json::json!("#FF8A00")));
    assert_eq!((&v["items"][1]["size"], &v["items"][1]["bold"]), (&serde_json::json!(200.0), &serde_json::json!(true)));
    assert!(v["items"][1].get("align").is_none());
}

/// It may ask instead of guessing; the answers go back and it is told not to ask again.
#[test]
fn questions_are_asked_and_their_answers_sent() {
    let ask = r#"<questions>[{"question": "Who is it for?", "options": ["Parents", "Pupils", "a", "b", "c"]}, {"question": " "}]</questions>"#;
    let fake = Fake::answering(&[ask]);
    match outline(&fake, Some(&key()), &brief(3, false)) {
        Err(Error::Asks(q)) => {
            assert_eq!(q.len(), 1);
            assert_eq!((q[0].text.as_str(), q[0].options.len()), ("Who is it for?", reply::MAX_OPTIONS));
        }
        other => panic!("{other:?}"),
    }
    assert!(!fake.prompts.lock().unwrap()[0].user.contains("<answers>"));
    let fake = Fake::answering(&["<outline>\nA\nB\nC\n</outline>"]);
    let answered = Brief { answers: vec![("Who is it for?".into(), "Parents".into()), ("How long?".into(), String::new())], ..brief(3, false) };
    outline(&fake, Some(&key()), &answered).unwrap();
    let asked = &fake.prompts.lock().unwrap()[0].user;
    assert!(asked.contains("Q: Who is it for?\nA: Parents") && asked.contains("use your judgement") && asked.contains("Do not ask again"), "{asked}");
    assert!(matches!(reply::asks("<questions>[]</questions>"), Err(Error::BadReply(_))));
    assert_eq!(reply::asks("<questions>[]</questions><outline>A</outline>"), Ok(()), "a finished answer is used");
}

/// Titles, bullets and speaker notes follow the plain-writing rules, whichever way they are asked for.
#[test]
fn every_prompt_that_writes_carries_the_writing_rules() {
    let (b, l, slide) = (brief(3, false), look(false), SlideSpec::default());
    for p in [
        crate::prompt::outline(&b),
        crate::prompt::slides(&b, &["A".to_owned()]),
        crate::prompt::edit(&slide, "Simpler", &l),
        crate::prompt::revise(&[(0, slide.clone())], "Simpler", &l),
    ] {
        assert!(p.system.contains(crate::prompt::PLAIN_WRITING), "{}", p.system);
    }
}
