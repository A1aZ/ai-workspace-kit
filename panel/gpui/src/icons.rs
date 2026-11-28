use gpui::{AssetSource, Hsla, SharedString, Svg, prelude::*, px, svg};
use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(crate) struct Icon {
    path: &'static str,
    bytes: &'static [u8],
}

macro_rules! embedded_icons {
    ($($name:ident => $file:literal),+ $(,)?) => {
        impl Icon {
            $(
                pub(crate) const $name: Self = Self {
                    path: concat!("icons/", $file),
                    bytes: include_bytes!(concat!("../assets/icons/", $file)),
                };
            )+
            const ALL: &[Self] = &[$(Self::$name),+];
        }
    };
}

embedded_icons! {
    CHECKLIST => "clipboard-list.svg",
    SEND => "send.svg",
    PLAY => "play.svg",
    CHECK => "check.svg",
    MERGE => "merge.svg",
    BUG_OFF => "bug-off.svg",
    REFRESH => "refresh.svg",
    PIN => "pin.svg",
    CHEVRONS_UP => "chevrons-up.svg",
    CHEVRON_DOWN => "chevron-down.svg",
}

impl Icon {
    pub(crate) fn render(self, size: f32, color: Hsla) -> Svg {
        svg()
            .path(self.path)
            .size(px(size))
            .flex_none()
            .text_color(color)
    }
}

pub(crate) struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path == path)
            .map(|icon| Cow::Borrowed(icon.bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .filter(|icon| icon.path.starts_with(path))
            .map(|icon| icon.path.into())
            .collect())
    }
}
