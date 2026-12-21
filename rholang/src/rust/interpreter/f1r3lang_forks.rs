use std::collections::BTreeMap;

use mettail_grammar_core::CategoryId;
use mettail_lalr::Table;
use mettail_lalr_driver::{Lexer, Parse, Stopped};
use mettail_rholang_codegen::GroundTerm;

use super::f1r3lang_ddl::{
    value_ground_term, InstalledTheory, ReflectionAllowance, RuntimeTemplateHole,
    RuntimeTemplatePiece, DISTINCT_PARSES, PARSE_LIMIT, TERM_BODY_BYTES,
};
use super::f1r3lang_holes::{choose_reading, HoleChoice, SortOrder};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForkCounts {
    pub branches: usize,
    pub finished: usize,
    pub refused: usize,
    pub clones: usize,
    pub shifted_before_clones: u64,
    pub most_shifted_before_a_clone: u64,
    pub shifts: u64,
    pub reductions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkedReading {
    pub term: GroundTerm,
    pub sorts: BTreeMap<String, String>,
    pub counts: ForkCounts,
}

pub fn too_many_branches() -> String {
    format!(
        "{PARSE_LIMIT}the term has more than {DISTINCT_PARSES} readings of its holes; write the \
         sorts of its holes"
    )
}

pub fn fork_template(
    theory: &InstalledTheory,
    table: &Table,
    root: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
) -> Result<(Vec<GroundTerm>, ForkCounts), String> {
    if body > TERM_BODY_BYTES {
        return Err(format!(
            "{PARSE_LIMIT}the term's body is {body} bytes and a body may be at most \
             {TERM_BODY_BYTES} bytes"
        ));
    }
    let grammar = theory.grammar();
    let lexer = Lexer::new(table, grammar, pieces, holes).map_err(|error| format!("{error:?}"))?;
    let first = Parse::new(table, grammar, &lexer, root).map_err(|error| format!("{error:?}"))?;
    let mut counts = ForkCounts {
        branches: 1,
        ..ForkCounts::default()
    };
    let mut open = vec![first];
    let mut terms = Vec::new();
    let mut first_refusal = None;
    while let Some(mut parse) = open.pop() {
        match parse.step_to_choice() {
            Stopped::Choice { sorts, .. } => {
                counts.branches += sorts.len().saturating_sub(1);
                if counts.branches > DISTINCT_PARSES {
                    return Err(too_many_branches());
                }
                for sort in sorts.iter().rev() {
                    let mut branch = parse.clone();
                    counts.clones += 1;
                    counts.shifted_before_clones += parse.shifts();
                    counts.most_shifted_before_a_clone =
                        counts.most_shifted_before_a_clone.max(parse.shifts());
                    branch.choose(*sort).map_err(|error| format!("{error:?}"))?;
                    open.push(branch);
                }
            }
            Stopped::Done(parsed) => {
                counts.finished += 1;
                counts.shifts += parse.shifts();
                counts.reductions += parse.reductions();
                let mut named = names.clone();
                for literal in &parsed.literals {
                    named.insert(literal.slot, literal.written.clone());
                }
                terms.push(value_ground_term(theory, &parsed.term, &named, allowance)?);
            }
            Stopped::Refused(error) => {
                counts.refused += 1;
                counts.shifts += parse.shifts();
                counts.reductions += parse.reductions();
                first_refusal.get_or_insert(error);
            }
        }
    }
    if terms.is_empty() {
        return Err(match first_refusal {
            Some(error) => format!("{error:?}"),
            None => "the template has no reading".to_string(),
        });
    }
    Ok((terms, counts))
}

pub fn read_template_forked(
    theory: &InstalledTheory,
    table: &Table,
    order: &SortOrder,
    choice: HoleChoice,
    root: (CategoryId, &str),
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
) -> Result<ForkedReading, String> {
    let (mut terms, counts) =
        fork_template(theory, table, root.0, pieces, holes, names, body, allowance)?;
    let unsorted: Vec<String> = holes
        .iter()
        .filter(|hole| hole.category.is_none())
        .filter_map(|hole| names.get(&hole.id).cloned())
        .collect();
    let reading = choose_reading(order, choice, root.1, &terms, &unsorted)
        .map_err(|error| error.to_string())?;
    Ok(ForkedReading {
        term: terms.swap_remove(reading.index),
        sorts: reading.sorts,
        counts,
    })
}
