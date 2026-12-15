//! Lucide icons that gpui-kit's default bundle leaves out (license in
//! `assets/icons/LICENSE-LUCIDE`). Built into the binary, so they need no
//! asset source.

use gpui_kit::component::Icon;

pub fn trash() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/trash.svg"))
}

pub fn circle_minus() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/circle-minus.svg"))
}

pub fn paintbrush() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/paintbrush.svg"))
}
