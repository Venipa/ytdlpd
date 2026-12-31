//! Copied links: when a copy counts and what it leads to. Pure, the clock comes in from outside;
//! the window and its state are [`super::Shelf`]'s.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use domain::{ClipAction, CopiedTrigger, MatchKind, ShelfSettings, SiteRule, rule_for};

/// Writes closer together than this are one copy: programs may write the clipboard several times.
// shortcut: not measured per program, widen it if one copy ever counts as two
const BURST: Duration = Duration::from_millis(100);
/// The second copy of "twice" has to come this soon.
const TWICE: Duration = Duration::from_millis(900);
/// The same link is offered again only after this.
const AGAIN: Duration = Duration::from_secs(60);
/// "Not for an hour".
const QUIET: Duration = Duration::from_secs(3600);

/// One write of the clipboard, as the platform saw it.
#[derive(Debug, Clone, Default)]
pub struct Clip {
    /// The http(s) links in the text. Left empty for private content, whose text is not read.
    pub links: Vec<String>,
    /// Marked as not to be looked at (password managers).
    pub private: bool,
    /// Written by this app.
    pub own: bool,
    /// This app is in front: the strip offers it there.
    pub in_front: bool,
    /// A program fills the screen.
    pub full_screen: bool,
}

struct Last {
    links: Vec<String>,
    first: Instant,
    latest: Instant,
    /// A second copy would still count.
    armed: bool,
}

/// What earlier copies left behind. In memory only.
#[derive(Default)]
pub struct Copies {
    last: Option<Last>,
    offered: HashMap<String, Instant>,
    quiet_until: Option<Instant>,
}

impl Copies {
    /// The links of this write the shelf should now deal with; mostly none.
    pub fn take(&mut self, clip: &Clip, shelf: &ShelfSettings, now: Instant) -> Vec<String> {
        let off = !shelf.on || !shelf.copied.on;
        let shut = clip.private || clip.own || clip.in_front || clip.full_screen;
        if off || shut || clip.links.is_empty() || self.quiet_until.is_some_and(|t| now < t) {
            self.last = None;
            return Vec::new();
        }
        if shelf.copied.trigger == CopiedTrigger::Twice {
            return match &mut self.last {
                Some(l) if l.links == clip.links && now - l.latest < BURST => {
                    l.latest = now;
                    Vec::new()
                }
                Some(l) if l.links == clip.links && l.armed && now - l.first <= TWICE => {
                    (l.armed, l.latest) = (false, now);
                    clip.links.clone()
                }
                last => {
                    *last = Some(Last {
                        links: clip.links.clone(),
                        first: now,
                        latest: now,
                        armed: true,
                    });
                    Vec::new()
                }
            };
        }
        self.offered.retain(|_, at| now - *at < AGAIN);
        clip.links
            .iter()
            .filter(|link| !self.offered.contains_key(*link))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .inspect(|link| {
                self.offered.insert(link.clone(), now);
            })
            .collect()
    }

    /// Nothing for an hour.
    pub fn quiet(&mut self, now: Instant) {
        self.quiet_until = Some(now + QUIET);
    }
}

/// (added at once, offered). A site rule that says what to do with the clipboard wins; else a
/// link counts when an extractor knows its page.
pub fn sorted(
    rules: &[SiteRule],
    links: Vec<String>,
    known: &dyn Fn(&str) -> bool,
) -> (Vec<String>, Vec<String>) {
    let (mut add, mut ask) = (Vec::new(), Vec::new());
    for link in links {
        match rule_for(rules, &link).and_then(|(_, r)| r.clipboard) {
            Some(ClipAction::Add) => add.push(link),
            Some(ClipAction::Ask) => ask.push(link),
            Some(ClipAction::Ignore) => {}
            None if known(&link) => ask.push(link),
            None => {}
        }
    }
    (add, ask)
}

/// "Never for <site>": a rule for the site that ignores the clipboard. What an earlier rule
/// chose for such a link is kept, since only the first match counts.
pub fn never(rules: &mut Vec<SiteRule>, link: &str, id: String) {
    let site = domain::domain_of(link);
    if site.is_empty() {
        return;
    }
    let found = rule_for(rules, link).map(|(i, _)| i);
    if let Some(rule) = found.map(|i| &mut rules[i])
        && rule.kind == MatchKind::Domain
        && rule.pattern.trim().eq_ignore_ascii_case(&site)
    {
        rule.clipboard = Some(ClipAction::Ignore);
        return;
    }
    let mut rule = found.map(|i| rules[i].clone()).unwrap_or_default();
    (rule.id, rule.on, rule.kind, rule.pattern) = (id, true, MatchKind::Domain, site);
    rule.clipboard = Some(ClipAction::Ignore);
    rules.insert(0, rule);
}

#[cfg(test)]
mod tests;
