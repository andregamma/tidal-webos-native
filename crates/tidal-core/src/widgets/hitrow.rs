//! One mixed search result as a row: artwork (round for an artist), title and subtitle. The quick
//! answer on the Search page and the "Top results" tab share it.

use crate::draw::DrawList;
use crate::geom::Rect;
use crate::model::Card;
use crate::text::fit_text;
use crate::{ui, Cx};

const ART: f32 = 76.0;

/// `x` is the left edge of the artwork, `w` the row's width.
pub fn draw(out: &mut DrawList, cx: &Cx, x: f32, y: f32, w: f32, card: &Card) {
    let t = &cx.theme;
    let art = Rect::new(x, y + 8.0, ART, ART);
    if card.artist.is_some() {
        ui::portrait(out, cx, art, card.art_seed, card.art.as_deref(), 160);
    } else {
        ui::cover(out, cx, art, card.art_seed, card.art.as_deref(), 160, 12.0);
    }
    let text_w = w - ART - 28.0 - 24.0;
    out.text(x + 104.0, y + 12.0, 30.0, t.text, &fit_text(cx.m, &card.title, 30.0, text_w));
    out.text(x + 104.0, y + 54.0, 24.0, t.text_dim, &fit_text(cx.m, &card.subtitle, 24.0, text_w));
}
