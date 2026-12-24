//! A slide shares the reader's bitmaps, but never changes the scrolling layout.

use super::{MAX_RENDERING, Reader, State, Target, bitmap_size, page_box, paint_page};
use gpui_kit::*;
use paper_pdf::PageSize;

fn fit(page: PageSize, viewport: Size<Pixels>, device: f32) -> (f32, f32) {
    let scale =
        (f32::from(viewport.width) / page.width).min(f32::from(viewport.height) / page.height);
    page_box(page, scale, device)
}

impl Reader {
    pub fn slide(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.release_far_pages(page..page + 1, window, cx);
        let viewport = window.viewport_size();
        let device = window.scale_factor();
        let State::Open { sizes, .. } = &self.state else {
            unreachable!()
        };
        let (width, height) = fit(sizes[page], viewport, device);
        let nearby = [
            Some(page),
            (page + 1 < sizes.len()).then_some(page + 1),
            page.checked_sub(1),
        ];
        let pages = nearby.map(|index| index.map(|i| (i, sizes[i])));
        for (index, size) in pages.into_iter().flatten() {
            if self.rendering.len() >= MAX_RENDERING {
                break;
            }
            let (w, h) = fit(size, viewport, device);
            let wanted = bitmap_size(w, h, device);
            if self.pages.get(&index).map(|p| p.size) != Some(wanted)
                && !self.rendering.contains(&index)
            {
                self.request(index, wanted, Target::Page, cx);
            }
        }
        let image = self.pages.get(&page).map(|p| p.image.clone());
        div()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .bg(white())
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_page(bounds, image, None, window);
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{PageSize, fit, px, size};

    #[test]
    fn mixed_pages_fit_independently_of_reading_zoom() {
        let wide = size(px(1280.), px(720.));
        let portrait = PageSize {
            width: 1200.,
            height: 1800.,
        };
        let slide = PageSize {
            width: 640.,
            height: 360.,
        };
        assert_eq!(fit(portrait, wide, 2.), (480., 720.));
        assert_eq!(fit(slide, wide, 2.), (1280., 720.));
        assert_eq!(fit(slide, size(px(720.), px(1280.)), 2.), (720., 405.));
    }
}
