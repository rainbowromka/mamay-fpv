use std::fmt;
use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::renderer::{RenderError, Renderer};

pub const WINDOW_TITLE: &str = "Мамай FPV";
pub const INITIAL_WIDTH: u32 = 1280;
pub const INITIAL_HEIGHT: u32 = 720;

pub fn should_render(is_occluded: bool, is_minimized: bool) -> bool {
    !is_occluded && !is_minimized
}

fn window_attributes() -> WindowAttributes {
    Window::default_attributes()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(
            f64::from(INITIAL_WIDTH),
            f64::from(INITIAL_HEIGHT),
        ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppError {
    EventLoop(String),
    WindowCreation(String),
    Render(RenderError),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventLoop(details) => {
                write!(f, "Не удалось запустить оконный цикл приложения: {details}")
            }
            Self::WindowCreation(details) => {
                write!(f, "Не удалось создать окно приложения: {details}")
            }
            Self::Render(error) => write!(f, "Ошибка графики: {error}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<RenderError> for AppError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}

pub fn run() -> Result<(), AppError> {
    let event_loop = EventLoop::new().map_err(|error| AppError::EventLoop(error.to_string()))?;
    let mut app = App::default();

    event_loop
        .run_app(&mut app)
        .map_err(|error| AppError::EventLoop(error.to_string()))?;

    match app.fatal_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[derive(Default)]
struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    is_occluded: bool,
    fatal_error: Option<AppError>,
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: AppError) {
        self.fatal_error = Some(error);
        event_loop.exit();
    }

    fn resize_renderer(&mut self, event_loop: &ActiveEventLoop, width: u32, height: u32) {
        if let Some(renderer) = &mut self.renderer
            && let Err(error) = renderer.resize(width, height)
        {
            self.fail(event_loop, error.into());
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let window = match event_loop.create_window(window_attributes()) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.fail(event_loop, AppError::WindowCreation(error.to_string()));
                return;
            }
        };

        let renderer = match pollster::block_on(Renderer::new(
            Arc::clone(&window),
            event_loop.owned_display_handle(),
        )) {
            Ok(renderer) => renderer,
            Err(error) => {
                self.fail(event_loop, error.into());
                return;
            }
        };

        window.request_redraw();
        self.renderer = Some(renderer);
        self.window = Some(window);
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.renderer = None;
        self.window = None;
        self.is_occluded = false;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self
            .window
            .as_ref()
            .filter(|window| window.id() == window_id)
            .cloned()
        else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.resize_renderer(event_loop, size.width, size.height);
                if !self.is_occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = window.inner_size();
                self.resize_renderer(event_loop, size.width, size.height);
            }
            WindowEvent::Occluded(occluded) => {
                self.is_occluded = occluded;
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(renderer) = &mut self.renderer else {
                    return;
                };

                if !should_render(self.is_occluded, renderer.is_minimized()) {
                    return;
                }

                match renderer.render() {
                    Ok(()) => window.request_redraw(),
                    Err(error) => self.fail(event_loop, error.into()),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering_runs_only_when_visible_and_not_minimized() {
        assert!(should_render(false, false));
        assert!(!should_render(true, false));
        assert!(!should_render(false, true));
        assert!(!should_render(true, true));
    }

    #[test]
    fn window_attributes_use_expected_title_and_initial_size() {
        let attributes = window_attributes();
        assert_eq!(attributes.title, WINDOW_TITLE);
        assert!(attributes.resizable);
        assert_eq!(
            attributes.inner_size,
            Some(winit::dpi::Size::Logical(LogicalSize::new(
                f64::from(INITIAL_WIDTH),
                f64::from(INITIAL_HEIGHT),
            )))
        );
    }

    #[test]
    fn app_error_wraps_render_error_with_context() {
        let error = AppError::from(RenderError::AdapterNotFound);
        let message = error.to_string();
        assert!(message.starts_with("Ошибка графики:"));
        assert!(message.contains("графическое устройство"));
    }
}
