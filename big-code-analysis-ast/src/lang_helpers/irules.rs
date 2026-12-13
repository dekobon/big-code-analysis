//! iRules: the grammar's braced-word kind ids.

use crate::Irules;
use crate::getter::BracedWordKinds;
use crate::lang_helpers::tcl_family::BodyRowKinds;

/// The twin of [`crate::lang_helpers::tcl::BRACED_WORD_KINDS`], at this
/// grammar's own id block. Every field means what the Tcl table
/// documents; only the ids differ.
pub(crate) const BRACED_WORD_KINDS: BracedWordKinds = BracedWordKinds {
    value: Irules::BracedWordSimple as u16,
    script: Irules::BracedWord as u16,
    comment: Irules::Comment as u16,
    command: Irules::Command as u16,
    word_list: Irules::WordList as u16,
    simple_word: Irules::SimpleWord as u16,
    argument: Irules::Argument as u16,
    procedure: Irules::Procedure as u16,
    namespace: Irules::Namespace as u16,
    open_brace: Irules::LBRACE as u16,
};

/// The twin of [`crate::lang_helpers::tcl::BODY_ROW_KINDS`]: the comment and
/// line-feed ids the iRules collector's row readers use.
///
/// The iRules initial-body reader does not run `tcl_family::BodyRows` yet.
/// On every iRules test the two find the same block, but they differ on two
/// inputs that no test pins. Right after the opening brace, a lone CR leaves
/// the iRules reader with no block, while `BodyRows` takes the next comment
/// as the first row. And a continued comment row followed by a physically
/// blank row ends the iRules block, while `BodyRows` counts the blank row as
/// part of the continued row and reads on. `BodyRows` follows Tcl's line
/// ends in both, so switching is a behaviour change that needs regression
/// tests of its own. A backslash before LF or CR LF after the brace, with
/// only blanks around it, is one blank of the brace's row to Tcl and to
/// both readers: the next comment is the first row.
pub(crate) const BODY_ROW_KINDS: BodyRowKinds = BodyRowKinds {
    comment: Irules::Comment as u16,
    line_feed: Irules::LF as u16,
};
