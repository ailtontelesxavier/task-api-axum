use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn validate_task(title: &str) -> bool {
    !title.is_empty() && title.len() <= 100
}