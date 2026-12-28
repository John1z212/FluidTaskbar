//! Compiles the shaders while building, so the dock neither loads the compiler nor spends
//! start-up time on it.

use std::{env, error::Error, fs, path::Path};

use windows::{
    Win32::Graphics::Direct3D::{Fxc::*, ID3DBlob},
    core::{PCSTR, s},
};

/// Every file, and what begins in it.
const FILES: [(&str, &[PCSTR]); 5] = [
    ("glass", &[s!("cover"), s!("copy"), s!("blur"), s!("glass")]),
    ("sprites", &[s!("sprite_corner"), s!("sprite")]),
    ("flight", &[s!("drop_corner"), s!("drop"), s!("cloth_corner"), s!("cloth")]),
    ("cards", &[s!("card_corner"), s!("card")]),
    ("scenery", &[s!("paint_corner"), s!("paint")]),
];

fn main() -> Result<(), Box<dyn Error>> {
    shaders("src")
}

/// Leaves one `.cso` for each shader of `folder`. What they share stands in `shape.hlsl`.
pub fn shaders(folder: &str) -> Result<(), Box<dyn Error>> {
    let out = env::var("OUT_DIR")?;
    let read = |name: &str| {
        let file = format!("{folder}/{name}.hlsl");
        println!("cargo:rerun-if-changed={file}");
        fs::read_to_string(file)
    };
    let shared = read("shape").unwrap_or_default();
    for (file, entries) in FILES {
        let source = shared.clone() + &read(file)?;
        for entry in entries {
            // SAFETY: Made by `s!`.
            let name = unsafe { entry.to_string()? };
            let corner = name == "cover" || name.ends_with("_corner");
            let code = compile(&source, *entry, if corner { s!("vs_5_0") } else { s!("ps_5_0") })?;
            fs::write(Path::new(&out).join(name + ".cso"), code)?;
        }
    }
    Ok(())
}

fn compile(source: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    let how = D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_WARNINGS_ARE_ERRORS;
    let (text, name) = (source.as_ptr().cast(), s!("shader"));
    // SAFETY: The source outlives the call and both outputs are valid.
    let result = unsafe {
        D3DCompile(text, source.len(), name, None, None, entry, target, how, 0, &mut code, Some(&mut errors))
    };
    match (result, code) {
        (Ok(()), Some(code)) => Ok(bytes(&code)),
        (e, _) => Err(format!("{e:?}: {}", String::from_utf8_lossy(&errors.as_ref().map(bytes).unwrap_or_default()))),
    }
}

fn bytes(blob: &ID3DBlob) -> Vec<u8> {
    // SAFETY: A blob owns this many bytes for as long as it lives.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) }.to_vec()
}
