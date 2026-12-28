use super::evidence::{Decision, Point};
use super::*;

#[test]
fn eye_layouts_crop_the_same_synthetic_frame() {
    let full = eye("mono", 3960.);
    let top = eye("tb", 3960.);
    let left = eye("sbs", 3960.);
    assert_eq!((full.w, full.h), (512, 256));
    assert_eq!(top.px, &full.px[..full.px.len() / 2]);
    for (a, b) in left.px.chunks_exact(1024).zip(full.px.chunks_exact(2048)) {
        assert_eq!(a, &b[..1024]);
    }
    assert_ne!(left.px, eye("sbs", 4060.).px);
}

#[test]
fn synthetic_passage_uses_only_the_requested_interval() {
    let mut t = desk::Desk::new(crate::style::Params::default(), "Atlas").take;
    let base = desk::lab_version(&t);
    t.edits.give(crate::style::Passage {
        from: 4150,
        to: 5850,
        pack: "Birch".into(),
    });
    let changed = desk::lab_version(&t);
    assert_eq!(changed.len(), base.len());
    assert_eq!(changed[17].pos, 50);
    assert_eq!(base[17].pos, 75);
    for (a, b) in base.iter().zip(&changed) {
        if !(4150..=5850).contains(&a.at) {
            assert_eq!(a, b);
        }
    }
    t.edits
        .pins
        .push(crate::style::Action { at: 4250, pos: 85 });
    assert_eq!(desk::lab_version(&t)[17].pos, 85);
}

#[test]
fn allow_only_one_path_component() {
    for s in ["a2", "my-review", "win_1"] {
        assert!(safe(s).is_ok());
    }
    for s in [
        "",
        ".",
        "..",
        "runs/previous",
        "a\\b",
        "c:",
        "/tmp",
        "bad.json",
    ] {
        assert!(safe(s).is_err());
    }
}

#[test]
fn assertions_require_real_observations() {
    let v = json!({"a":{"b":[3.0, null]}, "title":"two words"});
    let was = json!({"a":{"b":[2, null]}});
    let pass = |k: &str, op: &str, n: Value| {
        runner::check(&v, &was, &(k.into(), op.into(), n))["pass"] == true
    };
    assert!(pass("a.b.0", "=", json!(3)));
    assert!(pass("a.b.0", ">", Value::Null));
    assert!(pass("a.b.1", "=", Value::Null));
    assert!(pass("a.b", "len", json!(2)));
    assert!(pass("title", "contains", json!("word")));
    assert!(!pass("a.b.1", "set", Value::Null));
    assert!(!pass("a.b.9", "=", Value::Null));
    assert!(!pass("title", "changed", Value::Null));
    assert!(!pass("title", "absent", Value::Null));
}

#[test]
fn review_and_approval_expire_independently() {
    let d = Decision {
        run: "unit".into(),
        key: "test/a/0".into(),
        token: "A".into(),
        frame: "one".into(),
        action: "ok".into(),
        note: String::new(),
        reviewer: "test".into(),
        at_ms: 0,
    };
    let mut p = Point {
        key: d.key.clone(),
        token: d.token.clone(),
        input: "start".into(),
        frame: Some(d.frame.clone()),
        state: Value::Null,
        checks: Value::Null,
        current: true,
        decision: None,
        baseline: None,
    };
    assert_eq!(p.status(), "pending");
    assert!(!p.reviewed());
    p.decision = Some(d.clone());
    assert!(p.reviewed());
    assert_eq!(p.baseline_state(), "none");
    p.baseline = Some(Decision {
        action: "approve".into(),
        ..d
    });
    assert_eq!(p.baseline_state(), "approved");
    p.current = false;
    assert_eq!(p.status(), "stale");
    assert_eq!(p.baseline_state(), "stale");
    p.current = true;
    p.token = "B".into();
    assert!(!p.reviewed());
    assert_eq!(p.baseline_state(), "stale");
    p.token = "A".into();
    p.frame = Some("other".into());
    assert_eq!(p.status(), "stale");
    assert_eq!(p.baseline_state(), "stale");
}

#[test]
fn difference_includes_alpha_and_unpaired_pixels() {
    let a = image::RgbaImage::new(1, 2);
    let mut b = image::RgbaImage::new(1, 2);
    assert_eq!(evidence::difference(&a, &b).1, 0);
    b.get_pixel_mut(0, 1).0[3] = 1;
    assert_eq!(evidence::difference(&a, &b).1, 1);
    assert_eq!(evidence::difference(&b, &image::RgbaImage::new(2, 2)).1, 3);
}

#[test]
fn reader_probe_can_see_a_named_button() {
    struct Reference;
    impl Render for Reference {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("test-button")
                .role(gpui::Role::Button)
                .aria_label("Calibration")
                .child("Calibrate")
        }
    }
    let mut host = host::headless().unwrap();
    let app = &mut host.app;
    let win = app
        .open_window(size(raw(260.), raw(90.)), |_, cx| cx.new(|_| Reference))
        .unwrap()
        .into();
    let mut driver = Driver::Wgpu(app);
    driver
        .visual(win)
        .unwrap()
        .simulate_accessibility_activation();
    let tree = driver
        .update(win, |w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            serde_json::from_str::<Value>(&w.debug_a11y_tree_json().unwrap()).unwrap()
        })
        .unwrap();
    assert!(
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == "Calibration"),
        "{tree}"
    );
}
