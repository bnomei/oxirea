//! A backend that paints nothing, for rule tests and CPU benchmarks on machines without a GPU.

use super::{Attachment, Backend, BackendError, GlyphPage, Recording, TextureDesc, TextureSlot};

/// Accepts uploads and effects without storing pixels or compiling shaders.
/// Reporting successful draws lets `Stage::painted` track repaint decisions, but readback fails.
pub(crate) struct Blind;

impl Backend for Blind {
    fn max_texture_size(&self) -> u32 {
        16_384
    }

    fn create_pictures(
        &mut self,
        _: TextureSlot,
        _: TextureDesc,
        _: u32,
        _: &[Vec<u8>],
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn update_rows(&mut self, _: TextureSlot, _: u32, _: &[u8]) -> Result<(), BackendError> {
        Ok(())
    }

    fn create_target(&mut self, _: TextureSlot, _: TextureDesc) -> Result<(), BackendError> {
        Ok(())
    }

    fn destroy_texture(&mut self, _: TextureSlot) {}

    fn create_effect(&mut self, _: &str, _: &str) -> Result<(), BackendError> {
        Ok(())
    }

    fn upload_glyphs(&mut self, _: GlyphPage<'_>) -> Result<(), BackendError> {
        Ok(())
    }

    fn begin(&mut self) {}

    fn paint(&mut self, _: Attachment, _: &Recording) -> Result<bool, BackendError> {
        Ok(true)
    }

    fn end(&mut self) {}

    fn finish(&mut self) {}

    fn read_target(&mut self, _: TextureSlot) -> Result<Vec<u8>, BackendError> {
        Err(BackendError(String::from("a blind stage has no pictures")))
    }
}
