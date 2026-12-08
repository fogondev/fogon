//! Binary entry point: all the logic is in the library so tests can reach it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fogon_desktop::run();
}
