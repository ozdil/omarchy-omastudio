#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = omastudio_engine::medium_format::hblm::decode_v2(data);

    if let Ok(xml) = std::str::from_utf8(data) {
        let _ = omastudio_engine::medium_format::lens::parse_lensfun(xml);
    }
});
