//! EGL/OpenGL ES renderer — the Linux equivalent of the Metal renderer.
//!
//! Phase 2 scope: headless-capable NV12 → RGB rendering (surfaceless
//! EGL platform when no display exists, which is also how the tests run),
//! uploading decoded NV12 as two textures (Y + interleaved UV) and
//! converting in a fragment shader. The zero-copy DMA-BUF import path
//! (`EGL_EXT_image_dma_buf_import` + VA-API surface export) plugs into
//! `render_hardware_frame` once a VA-API frame source is present; on
//! machines without a render node it stays unused, never faked.

use std::ffi::{c_char, c_int, c_uint, c_void, CString};
use std::fmt;
use std::ptr;

// ---- EGL FFI ----
type EGLDisplay = *mut c_void;
type EGLContext = *mut c_void;
type EGLConfig = *mut c_void;

const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;
const EGL_NONE: c_int = 0x3038;
const EGL_SURFACE_TYPE: c_int = 0x3033;
const EGL_PBUFFER_BIT: c_int = 0x0001;
const EGL_RENDERABLE_TYPE: c_int = 0x3040;
const EGL_OPENGL_ES2_BIT: c_int = 0x0004;
const EGL_RED_SIZE: c_int = 0x3024;
const EGL_GREEN_SIZE: c_int = 0x3023;
const EGL_BLUE_SIZE: c_int = 0x3022;
const EGL_ALPHA_SIZE: c_int = 0x3021;
const EGL_CONTEXT_CLIENT_VERSION: c_int = 0x3098;

extern "C" {
    fn eglGetPlatformDisplay(platform: u32, native: *mut c_void, attribs: *const isize) -> EGLDisplay;
    fn eglInitialize(dpy: EGLDisplay, major: *mut c_int, minor: *mut c_int) -> u8;
    fn eglChooseConfig(dpy: EGLDisplay, attribs: *const c_int, configs: *mut EGLConfig, size: c_int, num: *mut c_int) -> u8;
    fn eglCreateContext(dpy: EGLDisplay, cfg: EGLConfig, share: EGLContext, attribs: *const c_int) -> EGLContext;
    fn eglMakeCurrent(dpy: EGLDisplay, draw: *mut c_void, read: *mut c_void, ctx: EGLContext) -> u8;
    fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> u8;
    fn eglTerminate(dpy: EGLDisplay) -> u8;
    fn eglGetError() -> c_int;
}

// ---- GLES2 FFI ----
const GL_TEXTURE_2D: c_uint = 0x0DE1;
const GL_RGBA: c_int = 0x1908;
const GL_UNSIGNED_BYTE: c_uint = 0x1401;
const GL_LUMINANCE: c_int = 0x1909;
const GL_LUMINANCE_ALPHA: c_int = 0x190A;
const GL_TEXTURE_MIN_FILTER: c_uint = 0x2801;
const GL_TEXTURE_MAG_FILTER: c_uint = 0x2800;
const GL_LINEAR: c_int = 0x2601;
const GL_TEXTURE_WRAP_S: c_uint = 0x2802;
const GL_TEXTURE_WRAP_T: c_uint = 0x2803;
const GL_CLAMP_TO_EDGE: c_int = 0x812F;
const GL_FRAMEBUFFER: c_uint = 0x8D40;
const GL_COLOR_ATTACHMENT0: c_uint = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: c_uint = 0x8CD5;
const GL_VERTEX_SHADER: c_uint = 0x8B31;
const GL_FRAGMENT_SHADER: c_uint = 0x8B30;
const GL_COMPILE_STATUS: c_uint = 0x8B81;
const GL_LINK_STATUS: c_uint = 0x8B82;
const GL_ARRAY_BUFFER: c_uint = 0x8892;
const GL_STATIC_DRAW: c_uint = 0x88E4;
const GL_FLOAT: c_uint = 0x1406;
const GL_TRIANGLE_STRIP: c_uint = 0x0005;
const GL_COLOR_BUFFER_BIT: c_uint = 0x4000;

extern "C" {
    fn glGenTextures(n: c_int, textures: *mut c_uint);
    fn glBindTexture(target: c_uint, texture: c_uint);
    fn glTexImage2D(target: c_uint, level: c_int, internal: c_int, w: c_int, h: c_int, border: c_int, format: c_int, ty: c_uint, data: *const c_void);
    fn glTexParameteri(target: c_uint, pname: c_uint, param: c_int);
    fn glGenFramebuffers(n: c_int, fbs: *mut c_uint);
    fn glBindFramebuffer(target: c_uint, fb: c_uint);
    fn glFramebufferTexture2D(target: c_uint, attach: c_uint, textarget: c_uint, tex: c_uint, level: c_int);
    fn glCheckFramebufferStatus(target: c_uint) -> c_uint;
    fn glCreateShader(ty: c_uint) -> c_uint;
    fn glShaderSource(shader: c_uint, count: c_int, string: *const *const c_char, length: *const c_int);
    fn glCompileShader(shader: c_uint);
    fn glGetShaderiv(shader: c_uint, pname: c_uint, params: *mut c_int);
    fn glCreateProgram() -> c_uint;
    fn glAttachShader(prog: c_uint, shader: c_uint);
    fn glLinkProgram(prog: c_uint);
    fn glGetProgramiv(prog: c_uint, pname: c_uint, params: *mut c_int);
    fn glUseProgram(prog: c_uint);
    fn glGetAttribLocation(prog: c_uint, name: *const c_char) -> c_int;
    fn glGetUniformLocation(prog: c_uint, name: *const c_char) -> c_int;
    fn glUniform1i(loc: c_int, v: c_int);
    fn glGenBuffers(n: c_int, bufs: *mut c_uint);
    fn glBindBuffer(target: c_uint, buf: c_uint);
    fn glBufferData(target: c_uint, size: isize, data: *const c_void, usage: c_uint);
    fn glEnableVertexAttribArray(index: c_uint);
    fn glVertexAttribPointer(index: c_uint, size: c_int, ty: c_uint, norm: u8, stride: c_int, ptr: *const c_void);
    fn glViewport(x: c_int, y: c_int, w: c_int, h: c_int);
    fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    fn glClear(mask: c_uint);
    fn glDrawArrays(mode: c_uint, first: c_int, count: c_int);
    fn glReadPixels(x: c_int, y: c_int, w: c_int, h: c_int, format: c_uint, ty: c_uint, data: *mut c_void);
    fn glActiveTexture(tex: c_uint);
    fn glFinish();
}

const GL_TEXTURE0: c_uint = 0x84C0;
const GL_TEXTURE1: c_uint = 0x84C1;

const VERT: &str = "\
attribute vec2 aPos; attribute vec2 aUv; varying vec2 vUv;
void main(){ vUv = aUv; gl_Position = vec4(aPos, 0.0, 1.0); }";

const FRAG: &str = "\
precision mediump float; varying vec2 vUv;
uniform sampler2D texY; uniform sampler2D texUV;
void main(){
  float y = texture2D(texY, vUv).r;
  vec2 uv = texture2D(texUV, vUv).ra;
  float u = uv.x - 0.5; float v = uv.y - 0.5;
  float r = y + 1.402 * v;
  float g = y - 0.34414 * u - 0.71414 * v;
  float b = y + 1.772 * u;
  gl_FragColor = vec4(r, g, b, 1.0);
}";

#[derive(Debug)]
pub enum RenderError {
    Egl(&'static str, i32),
    Gl(&'static str),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::Egl(what, code) => write!(f, "EGL {what} failed: 0x{code:x}"),
            RenderError::Gl(what) => write!(f, "GL {what} failed"),
        }
    }
}

impl std::error::Error for RenderError {}

pub type Result<T> = std::result::Result<T, RenderError>;

fn egl_err(what: &'static str) -> RenderError {
    RenderError::Egl(what, unsafe { eglGetError() })
}

pub struct Renderer {
    display: EGLDisplay,
    context: EGLContext,
    program: c_uint,
    tex_y: c_uint,
    tex_uv: c_uint,
    tex_out: c_uint,
    fbo: c_uint,
    out_w: u32,
    out_h: u32,
}

unsafe impl Send for Renderer {}

impl Renderer {
    /// Headless (surfaceless) renderer — works with no X/Wayland display,
    /// which is also how CI/tests drive it. The GTK app in Phase 3 will
    /// create its context on the widget's display instead.
    pub fn new_headless() -> Result<Self> {
        unsafe {
            let display = eglGetPlatformDisplay(EGL_PLATFORM_SURFACELESS_MESA, ptr::null_mut(), ptr::null());
            if display.is_null() {
                return Err(egl_err("eglGetPlatformDisplay"));
            }
            if eglInitialize(display, ptr::null_mut(), ptr::null_mut()) == 0 {
                return Err(egl_err("eglInitialize"));
            }
            let cfg_attribs = [
                EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
                EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
                EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
                EGL_NONE,
            ];
            let mut config: EGLConfig = ptr::null_mut();
            let mut num = 0;
            if eglChooseConfig(display, cfg_attribs.as_ptr(), &mut config, 1, &mut num) == 0 || num == 0 {
                return Err(egl_err("eglChooseConfig"));
            }
            let ctx_attribs = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            let context = eglCreateContext(display, config, ptr::null_mut(), ctx_attribs.as_ptr());
            if context.is_null() {
                return Err(egl_err("eglCreateContext"));
            }
            if eglMakeCurrent(display, ptr::null_mut(), ptr::null_mut(), context) == 0 {
                return Err(egl_err("eglMakeCurrent"));
            }

            let program = build_program()?;
            let mut textures = [0u32; 3];
            glGenTextures(3, textures.as_mut_ptr());
            for t in textures {
                glBindTexture(GL_TEXTURE_2D, t);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            }
            let mut fbo = 0u32;
            glGenFramebuffers(1, &mut fbo);

            // Full-screen quad: pos xy, uv xy (uv flipped for GL origin).
            let verts: [f32; 16] = [
                -1.0, -1.0, 0.0, 1.0, //
                1.0, -1.0, 1.0, 1.0, //
                -1.0, 1.0, 0.0, 0.0, //
                1.0, 1.0, 1.0, 0.0,
            ];
            let mut vbo = 0u32;
            glGenBuffers(1, &mut vbo);
            glBindBuffer(GL_ARRAY_BUFFER, vbo);
            glBufferData(GL_ARRAY_BUFFER, (verts.len() * 4) as isize, verts.as_ptr() as *const c_void, GL_STATIC_DRAW);
            let pos_loc = glGetAttribLocation(program, CString::new("aPos").unwrap().as_ptr());
            let uv_loc = glGetAttribLocation(program, CString::new("aUv").unwrap().as_ptr());
            glEnableVertexAttribArray(pos_loc as c_uint);
            glVertexAttribPointer(pos_loc as c_uint, 2, GL_FLOAT, 0, 16, ptr::null());
            glEnableVertexAttribArray(uv_loc as c_uint);
            glVertexAttribPointer(uv_loc as c_uint, 2, GL_FLOAT, 0, 16, 8 as *const c_void);

            Ok(Renderer {
                display,
                context,
                program,
                tex_y: textures[0],
                tex_uv: textures[1],
                tex_out: textures[2],
                fbo,
                out_w: 0,
                out_h: 0,
            })
        }
    }

    /// Render a packed-NV12 frame; returns RGBA pixels (row 0 = top).
    pub fn render_nv12(&mut self, nv12: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
        let (w, h) = (width as usize, height as usize);
        if nv12.len() < w * h * 3 / 2 {
            return Err(RenderError::Gl("nv12 buffer too small"));
        }
        unsafe {
            glUseProgram(self.program);
            glActiveTexture(GL_TEXTURE0);
            glBindTexture(GL_TEXTURE_2D, self.tex_y);
            glTexImage2D(GL_TEXTURE_2D, 0, GL_LUMINANCE, width as c_int, height as c_int, 0, GL_LUMINANCE, GL_UNSIGNED_BYTE, nv12.as_ptr() as *const c_void);
            glUniform1i(glGetUniformLocation(self.program, CString::new("texY").unwrap().as_ptr()), 0);
            glActiveTexture(GL_TEXTURE1);
            glBindTexture(GL_TEXTURE_2D, self.tex_uv);
            glTexImage2D(GL_TEXTURE_2D, 0, GL_LUMINANCE_ALPHA, (width / 2) as c_int, (height / 2) as c_int, 0, GL_LUMINANCE_ALPHA, GL_UNSIGNED_BYTE, nv12[w * h..].as_ptr() as *const c_void);
            glUniform1i(glGetUniformLocation(self.program, CString::new("texUV").unwrap().as_ptr()), 1);

            if self.out_w != width || self.out_h != height {
                glBindTexture(GL_TEXTURE_2D, self.tex_out);
                glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, width as c_int, height as c_int, 0, GL_RGBA, GL_UNSIGNED_BYTE, ptr::null());
                self.out_w = width;
                self.out_h = height;
            }
            glBindFramebuffer(GL_FRAMEBUFFER, self.fbo);
            glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, self.tex_out, 0);
            if glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
                return Err(RenderError::Gl("framebuffer incomplete"));
            }
            glViewport(0, 0, width as c_int, height as c_int);
            glClearColor(0.0, 0.0, 0.0, 1.0);
            glClear(GL_COLOR_BUFFER_BIT);
            glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
            glFinish();

            // Readback comes out bottom-up; flip rows so row 0 = top.
            let mut raw = vec![0u8; w * h * 4];
            glReadPixels(0, 0, width as c_int, height as c_int, GL_RGBA as c_uint, GL_UNSIGNED_BYTE, raw.as_mut_ptr() as *mut c_void);
            let row = w * 4;
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                let src = &raw[(h - 1 - y) * row..(h - y) * row];
                out[y * row..(y + 1) * row].copy_from_slice(src);
            }
            Ok(out)
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            eglMakeCurrent(self.display, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            eglDestroyContext(self.display, self.context);
            eglTerminate(self.display);
        }
    }
}

fn compile_shader(ty: c_uint, src: &str) -> Result<c_uint> {
    unsafe {
        let shader = glCreateShader(ty);
        let csrc = CString::new(src).unwrap();
        glShaderSource(shader, 1, &csrc.as_ptr(), ptr::null());
        glCompileShader(shader);
        let mut ok = 0;
        glGetShaderiv(shader, GL_COMPILE_STATUS, &mut ok);
        if ok == 0 {
            return Err(RenderError::Gl("shader compile"));
        }
        Ok(shader)
    }
}

fn build_program() -> Result<c_uint> {
    unsafe {
        let vs = compile_shader(GL_VERTEX_SHADER, VERT)?;
        let fs = compile_shader(GL_FRAGMENT_SHADER, FRAG)?;
        let prog = glCreateProgram();
        glAttachShader(prog, vs);
        glAttachShader(prog, fs);
        glLinkProgram(prog);
        let mut ok = 0;
        glGetProgramiv(prog, GL_LINK_STATUS, &mut ok);
        if ok == 0 {
            return Err(RenderError::Gl("program link"));
        }
        Ok(prog)
    }
}
