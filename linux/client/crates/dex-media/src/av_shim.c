/* Tiny C shim: the few AVCodecContext/AVPacket/AVFrame field accesses
 * that must be compiled against the real FFmpeg headers instead of
 * mirroring struct layouts in Rust. */
#include <libavcodec/avcodec.h>
#include <libavutil/frame.h>
#include <libavutil/pixfmt.h>

/* Pixel-format enums shift between FFmpeg majors: resolve by name at
 * runtime against the actually-loaded libavutil instead of hardcoding. */
int dex_av_pixfmt(const char *name) { return (int)av_get_pix_fmt(name); }

void dex_av_set_hw_device_ctx(AVCodecContext *ctx, AVBufferRef *hw) {
    ctx->hw_device_ctx = hw;
}

void dex_av_set_get_format(AVCodecContext *ctx, void *cb, const int *pix_fmts) {
    (void)pix_fmts; /* the Rust callback hardcodes its preference order */
    ctx->get_format = (enum AVPixelFormat (*)(struct AVCodecContext *,
                                              const enum AVPixelFormat *))cb;
}

uint8_t *dex_av_packet_data(AVPacket *pkt) { return pkt->data; }

AVBufferRef *dex_av_frame_hw_ref(AVFrame *frame) { return frame->hw_frames_ctx; }
