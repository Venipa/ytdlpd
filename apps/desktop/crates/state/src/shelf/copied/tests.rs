use super::*;
use domain::{CopiedSettings, Preset, VideoQuality};

const A: &str = "https://a.example/v";
const B: &str = "https://b.example/v";

fn shelf(trigger: CopiedTrigger) -> ShelfSettings {
    ShelfSettings {
        on: true,
        copied: CopiedSettings {
            on: true,
            trigger,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn clip(links: &[&str]) -> Clip {
    Clip {
        links: links.iter().map(|l| l.to_string()).collect(),
        ..Default::default()
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn nothing_counts_while_off_private_own_in_front_or_full_screen() {
    let now = Instant::now();
    let on = shelf(CopiedTrigger::Once);
    assert_eq!(Copies::default().take(&clip(&[A]), &on, now), [A]);
    for off in [
        ShelfSettings {
            on: false,
            ..on.clone()
        },
        ShelfSettings {
            copied: Default::default(),
            ..on.clone()
        },
    ] {
        assert!(Copies::default().take(&clip(&[A]), &off, now).is_empty());
    }
    for shut in [
        Clip {
            private: true,
            ..clip(&[A])
        },
        Clip {
            own: true,
            ..clip(&[A])
        },
        Clip {
            in_front: true,
            ..clip(&[A])
        },
        Clip {
            full_screen: true,
            ..clip(&[A])
        },
    ] {
        assert!(
            Copies::default().take(&shut, &on, now).is_empty(),
            "{shut:?}"
        );
    }
}

#[test]
fn once_offers_a_link_again_only_after_a_minute() {
    let (now, on) = (Instant::now(), shelf(CopiedTrigger::Once));
    let mut copies = Copies::default();
    assert_eq!(copies.take(&clip(&[A]), &on, now), [A]);
    assert!(copies.take(&clip(&[A]), &on, now + ms(20)).is_empty());
    assert_eq!(copies.take(&clip(&[A, B]), &on, now + ms(5000)), [B]);
    assert!(copies.take(&clip(&[A]), &on, now + ms(59_000)).is_empty());
    assert_eq!(copies.take(&clip(&[A]), &on, now + ms(60_000)), [A]);
}

#[test]
fn twice_takes_two_copies_and_not_the_writes_of_one() {
    let (now, on) = (Instant::now(), shelf(CopiedTrigger::Twice));
    let mut copies = Copies::default();
    // one copy written three times
    for t in [0, 30, 90] {
        assert!(copies.take(&clip(&[A]), &on, now + ms(t)).is_empty(), "{t}");
    }
    // the second copy, itself written twice
    assert_eq!(copies.take(&clip(&[A]), &on, now + ms(300)), [A]);
    assert!(copies.take(&clip(&[A]), &on, now + ms(330)).is_empty());
    // a third one right after is not a new "twice"
    assert!(copies.take(&clip(&[A]), &on, now + ms(600)).is_empty());
    // too slow, or another link in between
    let mut copies = Copies::default();
    assert!(copies.take(&clip(&[A]), &on, now).is_empty());
    assert!(copies.take(&clip(&[A]), &on, now + ms(901)).is_empty());
    assert!(copies.take(&clip(&[B]), &on, now + ms(1200)).is_empty());
    assert!(copies.take(&clip(&[A]), &on, now + ms(1500)).is_empty());
    // and no minute to wait with "twice"
    assert_eq!(copies.take(&clip(&[A]), &on, now + ms(1800)), [A]);
    assert!(copies.take(&clip(&[A]), &on, now + ms(3000)).is_empty());
    assert_eq!(copies.take(&clip(&[A]), &on, now + ms(3300)), [A]);
}

#[test]
fn not_for_an_hour() {
    let (now, on) = (Instant::now(), shelf(CopiedTrigger::Once));
    let mut copies = Copies::default();
    copies.quiet(now);
    assert!(
        copies
            .take(&clip(&[A]), &on, now + ms(3_599_000))
            .is_empty()
    );
    assert_eq!(copies.take(&clip(&[A]), &on, now + ms(3_600_000)), [A]);
}

fn rule(pattern: &str, clipboard: Option<ClipAction>) -> SiteRule {
    SiteRule {
        on: true,
        pattern: pattern.into(),
        clipboard,
        ..Default::default()
    }
}

#[test]
fn a_rule_wins_over_the_extractors_in_both_directions() {
    let rules = [
        rule("add.example", Some(ClipAction::Add)),
        rule("ask.example", Some(ClipAction::Ask)),
        rule("no.example", Some(ClipAction::Ignore)),
        rule("plain.example", None),
    ];
    let link = |host: &str| format!("https://{host}/v");
    let links: Vec<String> = [
        "add.example",
        "ask.example",
        "no.example",
        "plain.example",
        "yt.example",
        "docs.example",
    ]
    .map(link)
    .into();
    // "no" is a known page, "add" and "ask" are not
    let known = |l: &str| l.contains("no.") || l.contains("yt.");
    let (add, ask) = sorted(&rules, links, &known);
    assert_eq!(add, [link("add.example")]);
    assert_eq!(ask, [link("ask.example"), link("yt.example")]);
}

#[test]
fn never_for_a_site_writes_a_rule_and_keeps_what_an_earlier_one_chose() {
    let preset = Some(Preset::Video(VideoQuality::P720));
    let mut broad = rule("a.example", Some(ClipAction::Add));
    broad.preset = preset;
    let mut rules = vec![broad];
    // its own rule: changed, not doubled
    never(&mut rules, "https://www.a.example/v", "1".into());
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].clipboard, Some(ClipAction::Ignore));
    // a subdomain: a rule in front, with the broad one's preset
    never(&mut rules, "https://m.a.example/v", "2".into());
    assert_eq!((rules.len(), rules[0].pattern.as_str()), (2, "m.a.example"));
    assert_eq!(
        (rules[0].preset, rules[0].clipboard),
        (preset, Some(ClipAction::Ignore))
    );
    never(&mut rules, "https://b.example/v", "3".into());
    assert_eq!(
        (rules.len(), rules[0].pattern.as_str(), rules[0].on),
        (3, "b.example", true)
    );
}
