use std::sync::Arc;

use colophon_api::{PostSummary, ProjectSummary, VideoSummary};
use dominator::{html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::{Mutable, Signal};

use colophon_admin_ui::app::App;
use colophon_admin_ui::components::{post_card, project_card, site_text, video_facade};
use colophon_admin_ui::loadable::{load_into, loadable_view, Loadable};
use colophon_admin_ui::reveal::reveal_on_scroll;

pub fn home_page(app: Arc<App>) -> Dom {
    html!("div", {
        .dwclass!("w-full")
        .child(hero(&app))
        .child(latest_writing(app.clone()))
        .child(featured_video(app.clone()))
        .child(projects_preview(app.clone()))
        .child(final_cta(&app))
    })
}

// ---------------------------------------------------------------------------
// Hero
// ---------------------------------------------------------------------------

fn hero(app: &Arc<App>) -> Dom {
    html!("section", {
        .dwclass!("w-full overflow-hidden")
        .style("position", "relative")
        .child(html!("div", {
            .attr("aria-hidden", "true")
            .style("position", "absolute")
            .style("top", "-20%")
            .style("right", "-10%")
            .style("width", "60rem")
            .style("height", "60rem")
            .style("background", "radial-gradient(circle, rgba(97, 189, 76, 0.14) 0%, rgba(97, 189, 76, 0.05) 35%, transparent 65%)")
            .style("pointer-events", "none")
            .style("animation", "cph-glow-drift 14s ease-in-out infinite")
        }))
        .child(html!("div", {
            .attr("aria-hidden", "true")
            .style("position", "absolute")
            .style("inset", "0")
            .style("background-image", "linear-gradient(rgba(125, 125, 135, 0.07) 1px, transparent 1px), linear-gradient(90deg, rgba(125, 125, 135, 0.07) 1px, transparent 1px)")
            .style("background-size", "44px 44px")
            .style("mask-image", "radial-gradient(ellipse 90% 70% at 50% 0%, black 30%, transparent 75%)")
            .style("pointer-events", "none")
        }))
        .child(html!("div", {
            .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-t-20 p-b-16 flex @lg:flex-row @<lg:flex-col gap-12 align-items-center")
            .style("position", "relative")
            .child(html!("div", {
                .dwclass!("flex flex-col gap-6 grow")
                .style("animation", "cph-fade-up 500ms ease-out")
                .child(html!("div", {
                    .class("font-code")
                    .dwclass!("text-apple-400 text-sm")
                    .text_signal(site_text(app, |s| s.hero_kicker.clone()))
                }))
                .child(html!("h1", {
                    .class("font-display")
                    .dwclass!("@sm:text-6xl @<sm:text-4xl font-extrabold text-woodsmoke-50 m-0 leading-tight")
                    .child(html!("span", { .text_signal(site_text(app, |s| format!("{} ", s.hero_title))) }))
                    .child(html!("span", {
                        .dwclass!("text-apple-300")
                        .style("text-shadow", "0 0 40px rgba(97, 189, 76, 0.35)")
                        .text_signal(site_text(app, |s| s.hero_highlight.clone()))
                    }))
                }))
                .child(html!("p", {
                    .dwclass!("text-woodsmoke-300 text-l m-0 leading-relaxed")
                    .style("max-width", "34rem")
                    .text_signal(site_text(app, |s| s.hero_subtitle.clone()))
                }))
                .child(html!("div", {
                    .dwclass!("flex @sm:flex-row @<sm:flex-col gap-4 align-items-center m-t-2")
                    .child(cta_primary(
                        site_text(app, |s| s.hero_primary_label.clone()),
                        site_text(app, |s| s.hero_primary_href.clone()),
                    ))
                    .child(cta_border(
                        site_text(app, |s| s.hero_secondary_label.clone()),
                        site_text(app, |s| s.hero_secondary_href.clone()),
                    ))
                    .child(html!("code", {
                        .class("font-code")
                        .dwclass!("text-woodsmoke-400 text-sm border border-woodsmoke-800 rounded-md p-l-3 p-r-3 p-t-1 p-b-1 select-all")
                        .style("background", "rgba(18, 18, 21, 0.6)")
                        .text("> cargo run -p colophon-server")
                    }))
                }))
            }))
            .child(terminal_card())
        }))
    })
}

fn cta_primary(
    label: impl Signal<Item = String> + 'static,
    href: impl Signal<Item = String> + 'static,
) -> Dom {
    html!("a", {
        .attr_signal("href", href)
        .dwclass!("text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
        .text_signal(label)
    })
}

fn cta_border(
    label: impl Signal<Item = String> + 'static,
    href: impl Signal<Item = String> + 'static,
) -> Dom {
    html!("a", {
        .attr_signal("href", href)
        .dwclass!("text-sm font-extrabold text-woodsmoke-200 border border-woodsmoke-700 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
        .text_signal(label)
    })
}

/// A static-label nav button (final-CTA buttons aren't part of the editable copy).
fn cta_link(label: &str, href: &str, primary: bool) -> Dom {
    html!("a", {
        .attr("href", href)
        .apply(|b| if primary {
            dwclass!(b, "text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
        } else {
            dwclass!(b, "text-sm font-extrabold text-woodsmoke-200 border border-woodsmoke-700 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
        })
        .text(label)
    })
}

fn terminal_card() -> Dom {
    html!("div", {
        .dwclass!("flex flex-col flex-none w-full")
        .style("max-width", "32rem")
        .style("animation", "cph-fade-up 700ms ease-out")
        .child(html!("div", {
            .dwclass!("rounded-lg border border-woodsmoke-800 overflow-hidden shadow-2xl")
            .style("background", "rgba(10, 10, 12, 0.85)")
            .style("backdrop-filter", "blur(6px)")
            .child(html!("div", {
                .dwclass!("flex flex-row align-items-center gap-2 p-l-4 p-r-4 h-10 border-b border-woodsmoke-800")
                .children([dot("#BD4C4C"), dot("#BD9F4C"), dot("#61BD4C")])
                .child(html!("span", {
                    .class("font-code")
                    .dwclass!("text-woodsmoke-500 text-xs m-l-2")
                    .text("~/colophon")
                }))
            }))
            .child(html!("pre", {
                .class("font-code")
                .dwclass!("text-sm p-6 m-0 leading-relaxed overflow-x-auto")
                .children([
                    term_line(vec![("$ ", "p"), ("trunk build --release", "c")]),
                    term_line(vec![("$ ", "p"), ("cargo run -p colophon-server", "c")]),
                    term_line(vec![("   Compiling ", "o"), ("colophon-api, colophon-server, example", "v")]),
                    term_line(vec![("    Finished ", "o"), ("release", "ok")]),
                    term_line(vec![("✓ ", "ok"), ("SPA + API on one Rust binary", "o")]),
                    term_line(vec![("λ ", "ok"), ("http://localhost:3000", "v")]),
                ])
            }))
        }))
        .child(html!("div", {
            .class("font-code")
            .dwclass!("text-xs m-t-3 flex flex-row gap-4")
            .child(html!("span", { .dwclass!("text-apple-400").text("[ok] axum · sqlite · dominator · dwind") }))
        }))
    })
}

fn dot(color: &str) -> Dom {
    html!("span", {
        .dwclass!("w-3 h-3 rounded-full flex-none")
        .style("background-color", color)
    })
}

fn term_line(parts: Vec<(&str, &str)>) -> Dom {
    html!("div", {
        .children(parts.into_iter().map(|(content, kind)| {
            html!("span", {
                .apply(|b| match kind {
                    "p" => dwclass!(b, "text-apple-400"),
                    "c" => dwclass!(b, "text-woodsmoke-100"),
                    "v" => dwclass!(b, "text-picton-blue-300"),
                    "ok" => dwclass!(b, "text-apple-300"),
                    _ => dwclass!(b, "text-woodsmoke-500"),
                })
                .text(content)
            })
        }))
    })
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

fn section_kicker(kicker: &str, title: impl Signal<Item = String> + 'static) -> Dom {
    html!("div", {
        .dwclass!("flex flex-col gap-2")
        .child(html!("div", { .class("font-code").dwclass!("text-apple-400 text-sm").text(kicker) }))
        .child(html!("h2", {
            .class("font-display")
            .dwclass!("@sm:text-4xl @<sm:text-2xl font-bold text-woodsmoke-50 m-0")
            .text_signal(title)
        }))
    })
}

fn view_all(label: &str, href: &str) -> Dom {
    html!("a", {
        .attr("href", href)
        .dwclass!("text-sm text-apple-400 m-t-8")
        .style("display", "inline-block")
        .text(label)
    })
}

fn latest_writing(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<PostSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_posts(None, Some(1), Some(4))
                .await
                .map(|r| r.items)
        }
    });

    html!("section", {
        .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-t-20 w-full")
        .child(section_kicker("// writing", site_text(&app, |s| s.home_writing_title.clone())))
        .child(loadable_view(state, |items| {
            html!("div", {
                .dwclass!("grid @md:grid-cols-2 @<md:grid-cols-1 gap-4 m-t-8")
                .apply(reveal_on_scroll)
                .children(items.into_iter().map(post_card))
            })
        }))
        .child(view_all("All posts →", "#/blog"))
    })
}

fn featured_video(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<VideoSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_videos(None, Some(1), Some(1))
                .await
                .map(|r| r.items)
        }
    });

    html!("section", {
        .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-t-20 w-full")
        .child(section_kicker("// video", site_text(&app, |s| s.home_video_title.clone())))
        .child(loadable_view(state, |items| match items.into_iter().next() {
            None => html!("div", { .dwclass!("text-sm text-woodsmoke-500 m-t-8").text("No videos yet.") }),
            Some(v) => html!("div", {
                .dwclass!("m-t-8 flex flex-col gap-3")
                .style("max-width", "48rem")
                .child(video_facade(&v.youtube_id, &v.title, v.thumbnail_url.as_deref()))
                .child(html!("span", {
                    .class("font-display")
                    .dwclass!("text-l font-extrabold text-woodsmoke-50")
                    .text(&v.title)
                }))
            }),
        }))
        .child(view_all("All videos →", "#/videos"))
    })
}

fn projects_preview(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<ProjectSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_projects(None, Some(1), Some(3))
                .await
                .map(|r| r.items)
        }
    });

    html!("section", {
        .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-t-20 w-full")
        .child(section_kicker("// projects", site_text(&app, |s| s.home_projects_title.clone())))
        .child(loadable_view(state, |items| {
            html!("div", {
                .dwclass!("grid @md:grid-cols-3 @<md:grid-cols-1 gap-4 m-t-8")
                .apply(reveal_on_scroll)
                .children(items.into_iter().map(project_card))
            })
        }))
        .child(view_all("All projects →", "#/projects"))
    })
}

fn final_cta(app: &Arc<App>) -> Dom {
    html!("section", {
        .dwclass!("w-full p-t-20 p-b-10")
        .child(html!("div", {
            .dwclass!("m-x-auto max-w-3xl p-l-4 p-r-4 flex flex-col gap-6 align-items-center")
            .child(html!("h2", {
                .class("font-display")
                .dwclass!("@sm:text-5xl @<sm:text-3xl font-extrabold text-woodsmoke-50 m-0 text-center")
                .child(html!("span", { .text_signal(site_text(app, |s| format!("{} ", s.cta_title))) }))
                .child(html!("span", {
                    .dwclass!("text-apple-300")
                    .style("text-shadow", "0 0 40px rgba(97, 189, 76, 0.35)")
                    .text_signal(site_text(app, |s| s.cta_highlight.clone()))
                }))
            }))
            .child(html!("p", {
                .dwclass!("text-woodsmoke-400 text-center m-0")
                .text_signal(site_text(app, |s| s.cta_subtitle.clone()))
            }))
            .child(html!("div", {
                .dwclass!("flex @sm:flex-row @<sm:flex-col gap-4 m-t-2")
                .child(cta_link("Read the blog", "#/blog", true))
                .child(cta_link("About me", "#/about", false))
            }))
        }))
    })
}
