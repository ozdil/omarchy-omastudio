#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = omastudio_engine::fuji::makernote::parse_jpeg(data);
    let _ = omastudio_engine::fuji::makernote::parse_makernote(data);

    if let Ok(text) = std::str::from_utf8(data) {
        if let Ok(profile) = omastudio_engine::fuji::fp1::parse(text) {
            let _ = omastudio_engine::fuji::fp1::write(&profile);
        }
        let _ = omastudio_engine::fuji::text::parse(text);
    }
});
