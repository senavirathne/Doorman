//! Doorman's icon beside the clock of Windows. A click opens the menu, which is the same as on a Mac, and so is the window.
//!
//! Windows starts this program when a user signs in. It has no more rights than the user.

mod app;
mod desktop;
mod events;
mod frame;
mod icons;
mod menu;
mod news;
mod registry;
mod taskbar;
mod theme;
mod web_view;

pub use app::run;
