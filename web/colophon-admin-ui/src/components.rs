//! Shared layout + presentational components.

use std::sync::Arc;

use colophon_api::{PostSummary, Project, ProjectSummary, SiteSettings};
use dominator::{clone, events, html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::{Mutable, Signal, SignalExt};

use crate::app::App;

/// A reactive string signal derived from the app's site settings. Renders the
/// built-in default instantly and updates in place when `/site` (or an admin
/// save) lands.
pub fn site_text(
    app: &Arc<App>,
    f: impl Fn(&SiteSettings) -> String + 'static,
) -> impl Signal<Item = String> {
    app.site.signal_ref(move |s| f(s))
}

pub fn top_nav(app: &Arc<App>) -> Dom {
    html!("nav", {
        .dwclass!("flex flex-row align-items-center gap-6 p-l-6 p-r-6 p-t-4 p-b-4 bg-woodsmoke-950")
        .style("border-bottom", "1px solid rgba(255,255,255,0.06)")
        .style("position", "sticky")
        .style("top", "0")
        .style("z-index", "10")
        .style("backdrop-filter", "blur(8px)")
        .child(html!("a", {
            .attr("href", "#/")
            .class("font-code")
            .dwclass!("text-apple-400 font-extrabold")
            .text_signal(site_text(app, |s| s.nav_brand.clone()))
        }))
        .child(nav_link("Blog", "#/blog"))
        .child(nav_link("Videos", "#/videos"))
        .child(nav_link("Projects", "#/projects"))
        .child(nav_link("About", "#/about"))
    })
}

pub fn nav_link(label: &str, href: &str) -> Dom {
    html!("a", {
        .attr("href", href)
        .dwclass!("text-sm text-woodsmoke-300")
        .text(label)
    })
}

pub fn footer(app: &Arc<App>) -> Dom {
    html!("footer", {
        .dwclass!("m-x-auto max-w-5xl p-l-4 p-r-4 p-t-16 p-b-10 flex flex-row align-items-center gap-4 text-woodsmoke-600 text-xs")
        .style("border-top", "1px solid rgba(255,255,255,0.06)")
        .child(html!("span", { .text_signal(site_text(app, |s| s.footer_text.clone())) }))
        .child(html!("a", {
            .attr("href", "#/admin")
            .dwclass!("text-woodsmoke-600")
            .text("Admin")
        }))
    })
}

/// Centered page content column.
pub fn page_container(children: Vec<Dom>) -> Dom {
    html!("div", {
        .dwclass!("m-x-auto max-w-5xl p-l-4 p-r-4 p-b-20")
        .children(children)
    })
}

pub fn section_header(title: &str, subtitle: &str) -> Dom {
    html!("div", {
        .dwclass!("flex flex-col gap-1 p-t-12")
        .child(html!("h2", {
            .class("font-display")
            .dwclass!("text-4xl font-extrabold text-woodsmoke-50")
            .text(title)
        }))
        .child(html!("p", {
            .dwclass!("text-sm text-woodsmoke-500")
            .text(subtitle)
        }))
    })
}

/// Reactive variant of [`section_header`] for public pages whose title/subtitle
/// come from the editable site settings.
pub fn section_header_signal(
    title: impl Signal<Item = String> + 'static,
    subtitle: impl Signal<Item = String> + 'static,
) -> Dom {
    html!("div", {
        .dwclass!("flex flex-col gap-1 p-t-12")
        .child(html!("h2", {
            .class("font-display")
            .dwclass!("text-4xl font-extrabold text-woodsmoke-50")
            .text_signal(title)
        }))
        .child(html!("p", {
            .dwclass!("text-sm text-woodsmoke-500")
            .text_signal(subtitle)
        }))
    })
}

pub fn empty_view(message: &str) -> Dom {
    html!("div", {
        .dwclass!("p-t-12 text-woodsmoke-500 text-sm")
        .text(message)
    })
}

pub fn post_card(post: PostSummary) -> Dom {
    let href = format!("#/blog/{}", post.slug);
    let excerpt = post.excerpt.clone().unwrap_or_default();
    let has_excerpt = !excerpt.is_empty();
    let date = post.published_at.clone().unwrap_or_default();
    let date = date.split('T').next().unwrap_or("").to_string();
    let tags = post.tags.clone();

    html!("a", {
        .attr("href", &href)
        .dwclass!("flex flex-col gap-3 p-6 rounded-lg border border-woodsmoke-800 transition-all hover:border-apple-700")
        .style("background", "rgba(18, 18, 21, 0.55)")
        .child(html!("span", {
            .class("font-display")
            .dwclass!("text-l font-extrabold text-woodsmoke-50 leading-tight")
            .text(&post.title)
        }))
        .apply_if(has_excerpt, move |b| {
            b.child(html!("p", {
                .dwclass!("text-sm text-woodsmoke-400 m-0 leading-relaxed")
                .text(&excerpt)
            }))
        })
        .child(html!("div", {
            .dwclass!("flex flex-row align-items-center gap-2 m-t-2")
            .child(html!("span", {
                .class("font-code")
                .dwclass!("text-xs text-woodsmoke-600")
                .text(&date)
            }))
            .children(tags.iter().take(3).map(|t| tag_pill(t)).collect::<Vec<_>>())
        }))
    })
}

pub fn posts_list(items: Vec<PostSummary>) -> Dom {
    if items.is_empty() {
        return empty_view("No posts yet.");
    }
    html!("div", {
        .dwclass!("grid @md:grid-cols-2 @<md:grid-cols-1 gap-4 p-t-8")
        .apply(crate::reveal::reveal_on_scroll)
        .children(items.into_iter().map(post_card))
    })
}

pub fn video_embed(youtube_id: &str) -> Dom {
    html!("div", {
        .dwclass!("w-full rounded-lg overflow-hidden")
        .style("aspect-ratio", "16 / 9")
        .child(html!("iframe", {
            // Autoplay once swapped in (the user already clicked the facade).
            .attr("src", &format!("https://www.youtube-nocookie.com/embed/{youtube_id}?autoplay=1"))
            .attr("title", "YouTube video")
            .attr("loading", "lazy")
            // The document sets `Referrer-Policy: no-referrer`, but YouTube's embed
            // player rejects playback (Error 153) when it can't see the embedding
            // origin. Override per-iframe so it sends the origin only (not the path).
            .attr("referrerpolicy", "strict-origin-when-cross-origin")
            .attr("allow", "accelerometer; autoplay; clipboard-write; encrypted-media; picture-in-picture")
            .attr("allowfullscreen", "")
            .style("width", "100%")
            .style("height", "100%")
            .style("border", "0")
        }))
    })
}

/// Click-to-load YouTube facade. Shows a thumbnail + play button and only loads
/// the third-party (cookie-setting) player iframe **after** the user clicks —
/// keeping YouTube's scripts/cookies/requests off the initial page load. The 16/9
/// wrapper reserves space so swapping in the iframe causes no layout shift.
pub fn video_facade(youtube_id: &str, title: &str, thumbnail_url: Option<&str>) -> Dom {
    let youtube_id = youtube_id.to_string();
    let title = title.to_string();
    let thumb = thumbnail_url
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{youtube_id}/hqdefault.jpg"));
    let playing = Mutable::new(false);

    html!("div", {
        .dwclass!("w-full")
        .child_signal(playing.signal().map(clone!(youtube_id, title, thumb, playing => move |is_playing| {
            Some(if is_playing {
                video_embed(&youtube_id)
            } else {
                video_facade_button(&thumb, &title, &playing)
            })
        })))
    })
}

fn video_facade_button(thumb: &str, title: &str, playing: &Mutable<bool>) -> Dom {
    html!("button", {
        .attr("type", "button")
        .attr("aria-label", &format!("Play video: {title}"))
        .dwclass!("w-full rounded-lg overflow-hidden cursor-pointer")
        .style("aspect-ratio", "16 / 9")
        .style("position", "relative")
        .style("display", "block")
        .style("padding", "0")
        .style("border", "0")
        .style("background-image", &format!("url('{thumb}')"))
        .style("background-size", "cover")
        .style("background-position", "center")
        .style("background-color", "#0d1117")
        // Play badge (pure CSS — no SVG/asset, no extra request).
        .child(html!("span", {
            .attr("aria-hidden", "true")
            .style("position", "absolute")
            .style("top", "50%")
            .style("left", "50%")
            .style("transform", "translate(-50%, -50%)")
            .style("width", "68px")
            .style("height", "48px")
            .style("border-radius", "14px")
            .style("background", "rgba(18, 18, 21, 0.78)")
            .style("display", "flex")
            .style("align-items", "center")
            .style("justify-content", "center")
            .child(html!("span", {
                .style("width", "0")
                .style("height", "0")
                .style("border-style", "solid")
                .style("border-width", "9px 0 9px 15px")
                .style("border-color", "transparent transparent transparent #ffffff")
                .style("margin-left", "3px")
            }))
        }))
        .event(clone!(playing => move |_: events::Click| {
            playing.set_neq(true);
        }))
    })
}

fn ext_link(label: &str, href: &str) -> Dom {
    html!("a", {
        .attr("href", href)
        .attr("target", "_blank")
        .attr("rel", "noopener")
        .dwclass!("text-sm text-apple-400")
        .text(label)
    })
}

fn tag_pill(tech: &str) -> Dom {
    html!("span", {
        .class("font-code")
        .dwclass!("text-xs text-apple-300 border border-woodsmoke-800 rounded-full p-l-2 p-r-2 p-t-1 p-b-1")
        .text(tech)
    })
}

pub fn project_card(p: ProjectSummary) -> Dom {
    let href = format!("#/projects/{}", p.slug);
    let tagline = p.tagline.clone().unwrap_or_default();
    let has_tagline = !tagline.is_empty();
    let tech = p.tech_stack.clone();
    let featured = p.featured;

    // The whole card links to the project detail page. External repo/live links
    // live on the detail page (an `<a>` can't legally nest other `<a>`s).
    html!("a", {
        .attr("href", &href)
        .dwclass!("flex flex-col gap-3 p-6 rounded-lg border border-woodsmoke-800 transition-all hover:border-apple-700")
        .style("background", "rgba(18, 18, 21, 0.55)")
        .child(html!("div", {
            .dwclass!("flex flex-row align-items-center gap-3")
            .child(html!("span", {
                .class("font-display")
                .dwclass!("text-l font-extrabold text-woodsmoke-50")
                .text(&p.name)
            }))
            .apply_if(featured, |b| b.child(html!("span", {
                .class("font-code")
                .dwclass!("text-xs text-apple-400 border border-apple-800 rounded-full p-l-2 p-r-2 p-t-1 p-b-1")
                .text("featured")
            })))
        }))
        .apply_if(has_tagline, move |b| {
            b.child(html!("p", { .dwclass!("text-sm text-woodsmoke-400 m-0 leading-relaxed").text(&tagline) }))
        })
        .apply_if(!tech.is_empty(), move |b| {
            b.child(html!("div", {
                .dwclass!("flex flex-row gap-2 p-t-1")
                .children(tech.iter().map(|t| tag_pill(t)).collect::<Vec<_>>())
            }))
        })
        .child(html!("span", {
            .class("font-code")
            .dwclass!("text-xs text-apple-400 m-t-2")
            .text("View project →")
        }))
    })
}

/// Full project detail view (rendered at `#/projects/{slug}`): the body plus the
/// external repo/live links that the card omits.
pub fn project_detail(p: Project) -> Dom {
    let tagline = p.tagline.clone().unwrap_or_default();
    let has_tagline = !tagline.is_empty();
    let tech = p.tech_stack.clone();
    let repo = p.repo_url.clone();
    let live = p.live_url.clone();
    let featured = p.featured;

    html!("article", {
        .dwclass!("m-x-auto max-w-3xl p-t-12 flex flex-col gap-4")
        .child(html!("div", {
            .dwclass!("flex flex-row align-items-center gap-3")
            .child(html!("h1", {
                .class("font-display")
                .dwclass!("text-4xl font-extrabold text-woodsmoke-50")
                .text(&p.name)
            }))
            .apply_if(featured, |b| b.child(html!("span", {
                .class("font-code")
                .dwclass!("text-xs text-apple-400 border border-apple-800 rounded-full p-l-2 p-r-2 p-t-1 p-b-1")
                .text("featured")
            })))
        }))
        .apply_if(has_tagline, move |b| {
            b.child(html!("p", { .dwclass!("text-l text-woodsmoke-300 m-0").text(&tagline) }))
        })
        .apply_if(!tech.is_empty(), move |b| {
            b.child(html!("div", {
                .dwclass!("flex flex-row gap-2")
                .children(tech.iter().map(|t| tag_pill(t)).collect::<Vec<_>>())
            }))
        })
        .child(html!("div", {
            .dwclass!("flex flex-row gap-4")
            .apply_if(repo.is_some(), move |b| b.child(ext_link("Code →", repo.as_deref().unwrap_or(""))))
            .apply_if(live.is_some(), move |b| b.child(ext_link("Live →", live.as_deref().unwrap_or(""))))
        }))
        // body_html is rendered + sanitized server-side; safe to inject.
        .child(html!("div", {
            .class("prose")
            .prop("innerHTML", p.body_html)
        }))
    })
}
