#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(xml) = std::str::from_utf8(data) {
        let (recipe, culling) = omastudio_engine::xmp::parse(xml);
        let _ = omastudio_engine::xmp::write(&recipe, &culling);
    }
});
