/// diff.rs — Changed-line to function mapping
///
/// # Responsibility
/// Given a set of changed line ranges (from the git module) and a set of
/// function spans (from the parser module), determine which functions were
/// modified.
///
/// # Two-sided analysis
/// The git module now produces separate `old_ranges` and `new_ranges` for
/// each changed file.  Callers invoke `find_changed_functions` twice:
///
/// 1. With `old_ranges` and functions parsed from the **old** blob — to
///    identify functions that had lines removed (deletion-only changes).
/// 2. With `new_ranges` and functions parsed from the **new** blob — to
///    identify functions that received new or modified lines.
///
/// Both result sets are then merged and deduplicated by the caller.
///
/// # Algorithm
/// Interval overlap check:
///
///   A function F with span [f_start, f_end] was modified if there exists at
///   least one changed range [c_start, c_end] such that
///       c_start <= f_end  AND  c_end >= f_start
///
/// O(functions × ranges) — adequate for a single file in Phase 1.
use crate::git::LineRange;
use crate::parser::FunctionSpan;

// ---------------------------------------------------------------------------
// Public data types
// ---------------------------------------------------------------------------

/// A function that was identified as changed by the diff.
///
/// Carries both the full span (for display) and the specific changed ranges
/// that overlap with it (for future use by the risk scorer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFunction {
    /// Function name, e.g. `"parse_file"`.
    pub name: String,
    /// First line of the function definition (1-based).
    pub start_line: u32,
    /// Last line of the function definition (1-based).
    pub end_line: u32,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Identify which functions in `functions` overlap with any range in
/// `changed_ranges`.
///
/// # Arguments
/// * `functions`      – all functions extracted from the file by the parser.
/// * `changed_ranges` – all line ranges flagged as changed by the git diff.
///
/// # Returns
/// A `Vec<ChangedFunction>` in the same order as `functions`, containing
/// only those that were touched.  Returns an empty vec if nothing overlaps
/// (e.g. only comments changed outside any function body).
pub fn find_changed_functions(
    functions: &[FunctionSpan],
    changed_ranges: &[LineRange],
) -> Vec<ChangedFunction> {
    functions
        .iter()
        .filter(|func| is_function_changed(func, changed_ranges))
        .map(|func| ChangedFunction {
            name: func.name.clone(),
            start_line: func.start_line,
            end_line: func.end_line,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

/// Returns `true` if `func`'s span overlaps with any range in `ranges`.
///
/// Two intervals [a, b] and [c, d] overlap when a <= d AND c <= b.
fn is_function_changed(func: &FunctionSpan, ranges: &[LineRange]) -> bool {
    ranges.iter().any(|r| {
        // Overlap condition for inclusive intervals:
        //   func.start_line <= r.end  AND  r.start <= func.end_line
        func.start_line <= r.end && r.start <= func.end_line
    })
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::LineRange;
    use crate::parser::FunctionSpan;

    // Helper: build a FunctionSpan without typing out all field names.
    fn span(name: &str, start: u32, end: u32) -> FunctionSpan {
        FunctionSpan {
            name: name.to_string(),
            start_line: start,
            end_line: end,
        }
    }

    // Helper: build a LineRange.
    fn range(start: u32, end: u32) -> LineRange {
        LineRange { start, end }
    }

    /// A change that falls entirely inside one function should identify
    /// exactly that function.
    #[test]
    fn change_inside_function_is_detected() {
        let functions = vec![span("foo", 1, 10), span("bar", 12, 20)];
        // Changed lines 5–7 are inside foo (lines 1–10).
        let ranges = vec![range(5, 7)];
        let changed = find_changed_functions(&functions, &ranges);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].name, "foo");
    }

    /// A change that spans two functions must flag both.
    #[test]
    fn change_spanning_two_functions_flags_both() {
        let functions = vec![span("foo", 1, 10), span("bar", 12, 20)];
        // This range covers both foo and bar.
        let ranges = vec![range(8, 15)];
        let changed = find_changed_functions(&functions, &ranges);
        assert_eq!(changed.len(), 2);
    }

    /// A change between two functions (in the gap) should flag neither.
    #[test]
    fn change_in_gap_between_functions_flags_none() {
        let functions = vec![span("foo", 1, 10), span("bar", 20, 30)];
        // Lines 11–19 are between the two functions.
        let ranges = vec![range(11, 19)];
        let changed = find_changed_functions(&functions, &ranges);
        assert!(
            changed.is_empty(),
            "expected no changed functions: {changed:?}"
        );
    }

    /// A change on the very first line of a function should count.
    #[test]
    fn change_on_first_line_of_function() {
        let functions = vec![span("foo", 5, 15)];
        let ranges = vec![range(5, 5)];
        let changed = find_changed_functions(&functions, &ranges);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].name, "foo");
    }

    /// A change on the very last line of a function should count.
    #[test]
    fn change_on_last_line_of_function() {
        let functions = vec![span("foo", 5, 15)];
        let ranges = vec![range(15, 15)];
        let changed = find_changed_functions(&functions, &ranges);
        assert_eq!(changed.len(), 1);
    }

    /// A change one line before the function starts must not flag it.
    #[test]
    fn change_one_line_before_function_does_not_flag_it() {
        let functions = vec![span("foo", 5, 15)];
        let ranges = vec![range(4, 4)];
        let changed = find_changed_functions(&functions, &ranges);
        assert!(changed.is_empty());
    }

    /// A change one line after the function ends must not flag it.
    #[test]
    fn change_one_line_after_function_does_not_flag_it() {
        let functions = vec![span("foo", 5, 15)];
        let ranges = vec![range(16, 16)];
        let changed = find_changed_functions(&functions, &ranges);
        assert!(changed.is_empty());
    }

    /// No changed ranges at all — nothing should be flagged.
    #[test]
    fn no_changed_ranges_flags_nothing() {
        let functions = vec![span("foo", 1, 10)];
        let changed = find_changed_functions(&functions, &[]);
        assert!(changed.is_empty());
    }

    /// No functions in the file — result is always empty.
    #[test]
    fn no_functions_flags_nothing() {
        let ranges = vec![range(1, 100)];
        let changed = find_changed_functions(&[], &ranges);
        assert!(changed.is_empty());
    }

    /// Multiple disjoint ranges must each be checked independently.
    #[test]
    fn multiple_ranges_are_each_checked() {
        let functions = vec![
            span("alpha", 1, 5),
            span("beta", 10, 15),
            span("gamma", 20, 25),
        ];
        // Two separate ranges, each touching a different function.
        let ranges = vec![range(3, 3), range(22, 22)];
        let changed = find_changed_functions(&functions, &ranges);
        let names: Vec<&str> = changed.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"alpha"), "{names:?}");
        assert!(!names.contains(&"beta"), "{names:?}");
        assert!(names.contains(&"gamma"), "{names:?}");
    }
}
