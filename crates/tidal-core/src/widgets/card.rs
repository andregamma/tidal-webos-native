//! One cover tile: focus ring, artwork (slightly enlarged while focused), title and subtitle under
//! it. Home shelves and the artist page's discography grids draw their cards with this.

use crate::draw::DrawList;
use crate::geom::Rect;
use crate::model::Card;
use crate::text::fit_text;
use crate::{ui, Cx};

/// Space a card's two text lines take under its artwork.
pub const TEXT_H: f32 = 84.0;

/// `base` is the artwork's square at rest; `focus` (0..1) is the card's focus animation. The ring
/// only shows while the content area has the focus. An artist card is drawn round.
pub fn draw(out: &mut DrawList, cx: &Cx, base: Rect, card: &Card, focus: f32, content_focused: bool) {
    let t = &cx.theme;
    let round = card.artist.is_some();
    let radius = if round { base.w / 2.0 } else { t.card_radius };
    if focus > 0.01 && content_focused {
        let ring = base.scaled(1.0 + 0.07 * focus).inset(-5.0);
        let ring_radius = if round { ring.w / 2.0 } else { t.card_radius + 8.0 };
        out.rect(ring, t.accent.mul_alpha(focus), ring_radius);
    }
    let art = base.scaled(1.0 + 0.05 * focus);
    if round {
        ui::portrait(out, cx, art, card.art_seed, card.art.as_deref(), base.w as u32);
    } else {
        ui::cover(out, cx, art, card.art_seed, card.art.as_deref(), 320, radius);
    }
    let title = fit_text(cx.m, &card.title, 26.0, base.w);
    out.text(base.x, base.bottom() + 18.0, 26.0, t.text, &title);
    let sub = fit_text(cx.m, &card.subtitle, 22.0, base.w);
    out.text(base.x, base.bottom() + 58.0, 22.0, t.text_dim, &sub);
}
