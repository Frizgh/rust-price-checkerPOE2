#![cfg_attr(windows, windows_subsystem = "windows")]
//! PriceCheck - лёгкий прайс-чекер для Path of Exile 2.
//! Пока окно закрыто, программа спит: нет таймеров, хуков клавиатуры, рисования и обращений к сети.
#[cfg(windows)]
#[path = "win.rs"]
mod win;

#[cfg(windows)]
fn main() { win::run() }

#[cfg(not(windows))]
fn main() { eprintln!("Программа работает под Windows"); }
