//! Fuzz Perl: parse, then every `Ast` walk.
//!
//! Perl's quote-like operators, heredocs and POD sections each exercise
//! a different part of the external scanner.

#![no_main]

use big_code_analysis::LANG;
use big_code_analysis_fuzz::walk_all;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    walk_all(LANG::Perl, data.to_vec());
});
