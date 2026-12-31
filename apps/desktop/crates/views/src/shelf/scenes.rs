//! Every state of the shelf as a picture, for `--screen shelf-…`: made-up content, real layout.
use domain::{AudioFormat as A, DownloadId, DownloadStatus, ErrorCode, Preset, ShelfChoices};
use domain::{ShelfPlace, VideoQuality as V};
use gpui::{Bounds, Context, Window, point, px, size};
use state::shelf::{
    Came, Choice, Done, FOOTER, Frame, Have, Header, Info, ROW, Read, Row, Tab, Target, layout,
    small,
};

use super::{Content, ShelfView};

const LINK: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

impl ShelfView {
    /// The view of the scene `name`, `None` for a name that is no scene.
    pub fn scene(name: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Self> {
        let content = content(name)?;
        let mut view = Self::new(window, cx);
        view.scene = Some(content);
        Some(view)
    }

    /// What a scene draws.
    pub fn scene_content(name: &str) -> Option<Content> {
        content(name)
    }
}

fn rows(default: Preset, extra: &[Choice], sizes: bool) -> Vec<Row> {
    let video = [V::Best, V::P1080, V::P720, V::P480].map(Preset::Video);
    let audio = [A::Best, A::Mp3, A::M4a].map(Preset::Audio);
    let size = [2_300, 435, 236, 127, 24, 35, 23];
    let mut rows: Vec<Row> = video
        .into_iter()
        .chain(audio)
        .zip(size)
        .map(|(preset, size)| Row {
            choice: Choice::Preset(preset),
            preset: Some(preset),
            dimmed: false,
            is_default: preset == default,
            size: sizes.then_some(size * 1_000_000),
            count: None,
        })
        .collect();
    rows.extend(extra.iter().chain([&Choice::Later]).map(|&choice| Row {
        choice,
        preset: None,
        dimmed: false,
        is_default: false,
        size: None,
        count: (choice == Choice::WholeList && sizes).then_some(47),
    }));
    rows
}

/// The tab, with one link or three, and its menu.
fn small_scene(name: &str, place: &ShelfPlace, work: gpui::Bounds<gpui::Pixels>) -> Content {
    if name == "shelf-copied-menu" {
        return Content::Menu {
            layout: small(
                work,
                place,
                &[Choice::Hour, Choice::Never, Choice::Settings],
            ),
            site: "youtube.com".into(),
            hot: Target::Choice(Choice::Hour),
        };
    }
    let (links, sites) = match name {
        "shelf-copied-tab" => (1, "youtube.com"),
        _ => (3, "youtube.com, vimeo.com"),
    };
    Content::Tab {
        layout: small(work, place, &[]),
        tab: Tab {
            links,
            sites: sites.into(),
            turn: 0,
        },
    }
}

fn content(name: &str) -> Option<Content> {
    let work = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1040.)));
    let mut place = ShelfPlace::default();
    let mut style = ShelfChoices::Rows;
    let default = Preset::Video(V::P1080);
    let mut header = Header {
        link: LINK.into(),
        links: 1,
        default,
        info: Info::Read(Read {
            title: Some("Small tools, a talk".into()),
            uploader: Some("Evening Talks".into()),
            duration_s: Some(1450.0),
            thumbnail_url: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg".into()),
            videos: None,
        }),
        have: None,
        in_list: false,
        list_videos: None,
        clicked: false,
        over: false,
    };
    let mut list = rows(default, &[], true);
    let mut target = Target::Default;
    match name {
        "shelf-offer" => (header.info, list) = (Info::NotRead, Vec::new()),
        "shelf-reading" => (header.info, list) = (Info::Reading, rows(default, &[], false)),
        "shelf-rows" => {}
        "shelf-rows-hot" => target = Target::Choice(Choice::Preset(Preset::Video(V::P720))),
        "shelf-buttons" => {
            style = ShelfChoices::Buttons;
            target = Target::Choice(Choice::Preset(Preset::Audio(A::Mp3)));
        }
        "shelf-rows-bottom" => (place.x, place.y) = (0.0, 0.855),
        "shelf-dimmed" => {
            for row in &mut list[..2] {
                row.dimmed = true;
            }
        }
        "shelf-list" => {
            (header.in_list, header.list_videos) = (true, Some(47));
            list = rows(default, &[Choice::WholeList], true);
        }
        "shelf-have" => {
            header.have = Some(Have {
                id: DownloadId(1),
                format: Some("1080p".into()),
            });
            list = rows(default, &[Choice::ShowInFolder], true);
        }
        "shelf-links" => {
            (header.links, header.info) = (12, Info::NotRead);
            list = rows(default, &[], false);
        }
        "shelf-failed" => {
            header.info = Info::Failed(ErrorCode::Private);
            list = rows(default, &[], false);
            for row in &mut list {
                row.dimmed = true;
            }
        }
        "shelf-confirm" | "shelf-stay" | "shelf-copied-rule" => {}
        // a copied link's shelf, clicked instead of dropped on
        "shelf-copied-rows" => header.clicked = true,
        "shelf-copied-buttons" => {
            header.clicked = true;
            style = ShelfChoices::Buttons;
            target = Target::Choice(Choice::Preset(Preset::Audio(A::Mp3)));
        }
        "shelf-copied-links" => {
            (header.links, header.info) = (3, Info::NotRead);
            header.clicked = true;
            list = rows(default, &[], false);
        }
        "shelf-copied-tab" | "shelf-copied-tabs" | "shelf-copied-menu" => {
            return Some(small_scene(name, &place, work));
        }
        _ => return None,
    }
    let choices: Vec<Choice> = list.iter().map(|r| r.choice).collect();
    let came: Vec<Came> = [
        (
            130,
            "Small tools, a talk",
            DownloadStatus::Downloading,
            0.04,
        ),
        (129, "Evening set", DownloadStatus::Downloading, 0.62),
        (128, "Harbour at night", DownloadStatus::Completed, 1.0),
    ]
    .into_iter()
    .rev()
    .map(|(id, title, status, progress)| Came {
        id: DownloadId(id),
        title: Some(title.into()),
        url: LINK.into(),
        status,
        progress,
    })
    .collect();
    let ending = match name {
        "shelf-confirm" | "shelf-copied-rule" => Some(FOOTER),
        "shelf-stay" => Some(came.len() as f32 * ROW + FOOTER),
        _ => None,
    };
    let layout = layout(Frame {
        work,
        place: &place,
        choices: style,
        rows: match ending {
            Some(_) => &[],
            None => &choices,
        },
        ending,
    });
    let layout = match header.clicked {
        true => layout.for_click(),
        false => layout,
    };
    Some(match name {
        "shelf-confirm" | "shelf-copied-rule" => Content::Done {
            layout,
            done: Done {
                title: Some("Small tools, a talk".into()),
                link: LINK.into(),
                preset: Some(default),
                count: 1,
                later: false,
                progress: Some(0.04),
                rule: (name == "shelf-copied-rule").then(|| "youtube.com".into()),
            },
        },
        "shelf-stay" => Content::Stay {
            layout,
            lines: came,
        },
        _ => Content::Held {
            layout,
            header,
            rows: list,
            target,
        },
    })
}
