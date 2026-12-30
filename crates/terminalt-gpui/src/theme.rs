use gpui::{Hsla, rgb, rgba};

pub fn bg_app() -> Hsla {
    rgb(0x02060d).into()
}

pub fn bg_surface() -> Hsla {
    rgb(0x050d18).into()
}

pub fn bg_elevated() -> Hsla {
    rgb(0x081525).into()
}

pub fn border_subtle() -> Hsla {
    rgba(0x94a3b828).into()
}

pub fn border_active() -> Hsla {
    rgb(0x3478e5).into()
}

pub fn accent() -> Hsla {
    rgb(0x3478e5).into()
}

pub fn accent_bright() -> Hsla {
    rgb(0x5f8cff).into()
}

pub fn success() -> Hsla {
    rgb(0x32d7a8).into()
}

pub fn warning() -> Hsla {
    rgb(0xf59e0b).into()
}

pub fn danger() -> Hsla {
    rgb(0xfb7185).into()
}

pub fn text_primary() -> Hsla {
    rgb(0xe6edf7).into()
}

pub fn text_secondary() -> Hsla {
    rgb(0x94a3b8).into()
}

pub fn text_muted() -> Hsla {
    rgb(0x64748b).into()
}
