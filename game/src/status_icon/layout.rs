//! Раскладка значков над сущностью (`StatusIconOverlay.Draw`): значки идут по приоритету;
//! основные складываются столбиком сверху вниз у левого или правого края рамки, `Mod`
//! ложится поверх последнего основного своей стороны, `Fixed` встаёт отдельно; значок, не
//! влезающий по высоте спрайта, пропускается.
//!
//! Как в SS14: высота для пропуска — границы спрайта, а не рамка `bounds`; сторона `None`
//! выбирает левую, пока слева не больше основных значков, чем справа.

use astrocore_math::{Box2, Vec2};

use super::data::{IconLayer, LocationPreference, StatusIconData};

/// Пикселей в тайле (`EyeManager.PixelsPerMeter`).
const PIXELS_PER_METER: f32 = 32.0;

/// Значок к раскладке: данные и размер картинки в пикселях.
pub struct LaidIcon<'a> {
    pub data: &'a StatusIconData,
    pub size: (u32, u32),
}

/// Левые нижние углы значков (в тайлах от середины сущности, по осям экрана); `None` —
/// значок не влез. `bounds` — рамка раскладки, `sprite_height` — высота границ спрайта в
/// тайлах, `sprite_offset` — сдвиг спрайта.
pub fn layout(
    icons: &[LaidIcon],
    bounds: Box2,
    sprite_height: f32,
    sprite_offset: Vec2,
) -> Vec<Option<Vec2>> {
    let (width, height) = (bounds.size().x, bounds.size().y);
    let limit = sprite_height * PIXELS_PER_METER;
    let (mut count_l, mut count_r) = (0, 0);
    let (mut acc_l, mut acc_r) = (0i64, 0i64);
    let mut out = Vec::with_capacity(icons.len());
    for icon in icons {
        let proto = icon.data;
        let (tex_w, tex_h) = (icon.size.0 as i64, icon.size.1 as i64);
        let offset = proto.offset as i64;
        let offset_h = proto.offset_horizontal as f32;
        let position = if proto.location_preference == LocationPreference::Fixed {
            Some(Vec2::new(
                sprite_offset.x - width / 2.0 + offset_h / PIXELS_PER_METER,
                sprite_offset.y + height / 2.0 - offset as f32 / PIXELS_PER_METER,
            ))
        } else if proto.location_preference == LocationPreference::Left
            || (proto.location_preference == LocationPreference::None && count_l <= count_r)
        {
            if (acc_l + tex_h) as f32 > limit {
                None
            } else {
                if proto.layer == IconLayer::Base {
                    acc_l += tex_h;
                    count_l += 1;
                }
                Some(Vec2::new(
                    sprite_offset.x - width / 2.0 + offset_h / PIXELS_PER_METER,
                    sprite_offset.y + height / 2.0 - (acc_l - offset) as f32 / PIXELS_PER_METER,
                ))
            }
        } else if (acc_r + tex_h) as f32 > limit {
            None
        } else {
            if proto.layer == IconLayer::Base {
                acc_r += tex_h;
                count_r += 1;
            }
            Some(Vec2::new(
                sprite_offset.x + width / 2.0 - (tex_w as f32 - offset_h) / PIXELS_PER_METER,
                sprite_offset.y + height / 2.0 - (acc_r - offset) as f32 / PIXELS_PER_METER,
            ))
        };
        out.push(position);
    }
    out
}
