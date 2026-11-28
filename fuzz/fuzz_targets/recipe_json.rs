#![no_main]

use libfuzzer_sys::fuzz_target;
use omastudio_engine::pipeline::curves::Curves;
use omastudio_engine::recipe::Recipe;
use omastudio_engine::xmp::Culling;

fuzz_target!(|data: &[u8]| {
    if let Ok(recipe) = serde_json::from_slice::<Recipe>(data) {
        let _ = Curves::from_recipe(&recipe);
        let _ = omastudio_engine::xmp::write(&recipe, &Culling::default());
    }
});
