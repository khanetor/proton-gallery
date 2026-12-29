use std::{collections::HashMap, sync::Arc};

use gpui_kit::{App, ImageCache, ImageCacheError, ImgResourceLoader, RenderImage, Resource, Window};

/// More than fits on a large screen. A decoded thumbnail takes up to 1 MB.
const MAX_IMAGES: usize = 400;

/// Keeps the images that were shown last. GPUI's own cache never lets go of any.
#[derive(Default)]
pub struct RecentImages {
    last_used: HashMap<Resource, u64>,
    clock: u64,
}

impl ImageCache for RecentImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        self.clock += 1;
        self.last_used.insert(resource.clone(), self.clock);
        if self.last_used.len() > MAX_IMAGES {
            let oldest = self.last_used.iter().min_by_key(|(_, used)| **used);
            let oldest = oldest.expect("the cache is not empty").0.clone();
            self.last_used.remove(&oldest);
            if let Some(Ok(image)) = window.get_asset::<ImgResourceLoader>(&oldest, cx) {
                cx.drop_image(image, Some(window));
            }
            cx.remove_asset::<ImgResourceLoader>(&oldest);
        }
        window.use_asset::<ImgResourceLoader>(resource, cx)
    }
}
