// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Bundles the Python modules of the standard library that controller scripts can import (`stdlib.rs` in the build
//! folder: name, whether it is a package, source).

use std::fmt::Write as _;
use std::path::Path;

/// What a script can import besides Lemon Studio's own modules and RustPython's native ones, with what those import.
/// None of it reaches files, processes or the network: the modules that would (`os`, `socket`...) are not here.
const MODULES: &[&str] = &[
    "__future__", "_collections_abc", "_py_warnings", "_weakrefset", "abc", "annotationlib", "ast", "_ast_unparse", "base64",
    "bisect", "calendar", "codecs", "codeop", "collections", "colorsys", "contextlib", "contextvars", "copy", "copyreg", "dataclasses", "datetime",
    "decimal", "_pydecimal", "dis", "encodings", "encodings.aliases", "encodings.ascii", "encodings.latin_1", "encodings.utf_8",
    "enum", "fractions", "functools", "graphlib", "hashlib", "heapq", "inspect", "io", "_opcode_metadata", "json", "json.decoder", "json.encoder", "json.scanner", "keyword", "linecache",
    "locale", "numbers", "opcode", "operator", "pprint", "queue", "random", "re", "re._casefix", "re._compiler", "re._constants",
    "re._parser", "reprlib", "statistics", "string", "struct", "textwrap", "threading", "_threading_local", "token", "tokenize",
    "traceback", "_colorize", "types", "typing", "warnings", "weakref",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let lib = Path::new(rustpython_pylib::LIB_PATH);
    let mut out = String::from("&[\n");
    for name in MODULES {
        let at = lib.join(name.replace('.', "/"));
        let (file, package) = if at.is_dir() { (at.join("__init__.py"), true) } else { (at.with_extension("py"), false) };
        assert!(file.is_file(), "no module {name} in the standard library");
        writeln!(out, "    ({name:?}, {package}, include_str!({:?})),", file.display().to_string()).unwrap();
    }
    out.push_str("]\n");
    let to = Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("stdlib.rs");
    std::fs::write(to, out).unwrap();
}
