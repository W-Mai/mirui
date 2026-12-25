use mirui::render::RenderError;
use mirui::render::texture::ColorFormat;
use mirui::surface::BackbufferPersistence;
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::transport::{PixelTransport, TransferFrame};

struct DummyTransport;

impl PixelTransport<Vec<u8>> for DummyTransport {
    type Transfer = Vec<u8>;

    fn buffer_slice(buf: &Vec<u8>) -> &[u8] {
        buf
    }

    fn buffer_slice_mut(buf: &mut Vec<u8>) -> &mut [u8] {
        buf
    }

    fn start(
        &mut self,
        buf: Vec<u8>,
        _frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (Vec<u8>, RenderError)> {
        Ok(buf)
    }

    fn wait(&mut self, transfer: Self::Transfer) -> Result<Vec<u8>, (Vec<u8>, RenderError)> {
        Ok(transfer)
    }
}

fn main() {
    let _ = FramebufSurface::ping_pong(
        vec![0u8; 16 * 16 * 2],
        vec![0u8; 16 * 16 * 2],
        16,
        16,
        ColorFormat::RGB565,
        DummyTransport,
    )
    .persistence(BackbufferPersistence::Persistent);
}
