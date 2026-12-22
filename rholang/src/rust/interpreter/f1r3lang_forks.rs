use std::collections::BTreeMap;

use mettail_grammar_core::{CategoryId, DynamicValue, GrammarCoreV1, SourceSpan, TokenPattern};
use mettail_lalr::{Lookahead, Table};
use mettail_lalr_driver::{DriverError, Lexer, Parse, Stopped};
use mettail_rholang_codegen::GroundTerm;

use super::f1r3lang_ddl::{
    value_ground_term_with_slots, InstalledTheory, ReflectionAllowance,
    ReflectionUse, RuntimeTemplateHole, RuntimeTemplatePiece, DISTINCT_PARSES, PARSE_LIMIT,
    TERM_BODY_BYTES,
};
use super::f1r3lang_ground::WrittenScalar;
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
    pub written: Vec<WrittenScalar>,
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
    let (readings, counts) = fork_readings(
        theory, table, root, pieces, holes, names, body, allowance, true,
    )?;
    Ok((
        readings.into_iter().map(|reading| reading.term).collect(),
        counts,
    ))
}

struct Reading {
    term: GroundTerm,
    value: DynamicValue,
    slots: BTreeMap<u32, String>,
    written: Vec<WrittenScalar>,
    literals: Vec<(SourceSpan, CategoryId)>,
}

fn sort_name(grammar: &GrammarCoreV1, sort: CategoryId) -> String {
    grammar
        .categories
        .iter()
        .find(|category| category.id == sort)
        .map(|category| category.name.clone())
        .unwrap_or_else(|| format!("sort {}", sort.0))
}

fn sorts_named(grammar: &GrammarCoreV1, sorts: &[CategoryId]) -> String {
    sorts
        .iter()
        .map(|sort| sort_name(grammar, *sort))
        .collect::<Vec<_>>()
        .join(", ")
}

fn expected_named(grammar: &GrammarCoreV1, expected: &[Lookahead]) -> String {
    let mut named: Vec<String> = expected
        .iter()
        .map(|lookahead| match lookahead {
            Lookahead::Token(token) => grammar
                .tokens
                .iter()
                .find(|definition| definition.id == *token)
                .map(|definition| match &definition.pattern {
                    TokenPattern::Literal(text) => format!("`{text}`"),
                    _ => format!("a {}", definition.name),
                })
                .unwrap_or_else(|| format!("token {}", token.0)),
            Lookahead::Hole(sort) => format!("a hole of sort {}", sort_name(grammar, *sort)),
            Lookahead::Literal(sort) => format!("a literal of sort {}", sort_name(grammar, *sort)),
            Lookahead::End => "the end of the term".to_string(),
        })
        .collect();
    named.sort();
    named.dedup();
    named.join(", ")
}

fn reached(error: &DriverError) -> u32 {
    match error {
        DriverError::NoToken { at } => *at,
        DriverError::Literal { at, .. }
        | DriverError::LiteralKind { at, .. }
        | DriverError::LiteralSort { at, .. }
        | DriverError::Syntax { at, .. }
        | DriverError::HoleSort { at, .. } => at.start,
        _ => 0,
    }
}

pub struct TemplateParse {
    value: DynamicValue,
    slots: BTreeMap<u32, String>,
    pub written: Vec<WrittenScalar>,
}

pub fn parse_template_readings(
    theory: &InstalledTheory,
    root: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
) -> Result<Vec<TemplateParse>, String> {
    let names: BTreeMap<u32, String> = holes
        .iter()
        .map(|hole| (hole.id, format!("h{}", hole.id)))
        .collect();
    let ample = ReflectionAllowance {
        work: u64::MAX,
        bytes: usize::MAX,
    };
    let (readings, _) = fork_readings(
        theory,
        theory.term_table()?,
        root,
        pieces,
        holes,
        &names,
        0,
        ample,
        true,
    )?;
    Ok(readings
        .into_iter()
        .map(|reading| TemplateParse {
            value: reading.value,
            slots: reading.slots,
            written: reading.written,
        })
        .collect())
}

pub fn parse_template(
    theory: &InstalledTheory,
    root: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
) -> Result<TemplateParse, String> {
    let mut readings = parse_template_readings(theory, root, pieces, holes)?;
    match readings.len() {
        1 => Ok(readings.remove(0)),
        count => Err(format!("expected one parse, found {count}")),
    }
}

pub fn template_term(
    theory: &InstalledTheory,
    parse: &TemplateParse,
    names: &BTreeMap<u32, String>,
    allowance: ReflectionAllowance,
) -> Result<(GroundTerm, ReflectionUse), String> {
    let mut named = names.clone();
    named.extend(parse.slots.clone());
    value_ground_term_with_slots(
        theory,
        &parse.value,
        &named,
        &parse.slots.keys().copied().collect(),
        allowance,
    )
}

pub const SLOT: &str = "^scalar";

pub fn no_reading(grammar: &GrammarCoreV1, error: &DriverError, branches: usize) -> String {
    let which = if branches > 1 {
        format!("none of the {branches} readings of the term's body parses; the one that gets furthest stops")
    } else {
        "the term's body does not parse; it stops".to_string()
    };
    match error {
        DriverError::Syntax { at, expected } => format!(
            "{which} at byte {} of the body, where one of these is expected: {}",
            at.start,
            expected_named(grammar, expected)
        ),
        DriverError::NoToken { at } => {
            format!("{which} at byte {at} of the body, where no token of the theory begins")
        }
        DriverError::Literal { at, message } => {
            format!("{which} at byte {} of the body: {message}", at.start)
        }
        DriverError::LiteralKind { at, written, takes } => format!(
            "{which} at byte {} of the body, where a scalar is written as a {written:?} and \
             only a literal of these sorts is taken: {}",
            at.start,
            sorts_named(grammar, takes)
        ),
        other => format!("{which}: {other:?}"),
    }
}

pub fn literal_of_several_sorts(
    grammar: &GrammarCoreV1,
    at: SourceSpan,
    sorts: &[CategoryId],
) -> String {
    format!(
        "the literal at byte {} of the body can be read at the sorts {}; write the term so that \
         one sort reads it",
        at.start,
        sorts_named(grammar, sorts)
    )
}

#[allow(clippy::too_many_arguments)]
fn fork_readings(
    theory: &InstalledTheory,
    table: &Table,
    root: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
    text_names: bool,
) -> Result<(Vec<Reading>, ForkCounts), String> {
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
    let mut open = vec![(first, Vec::<(SourceSpan, CategoryId)>::new())];
    let mut terms = Vec::new();
    let mut furthest: Option<DriverError> = None;
    while let Some((mut parse, literals)) = open.pop() {
        match parse.step_to_choice() {
            Stopped::Choice { hole, at, sorts } => {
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
                    let mut literals = literals.clone();
                    if hole.is_none() {
                        literals.push((at, *sort));
                    }
                    open.push((branch, literals));
                }
            }
            Stopped::Done(parsed) => {
                counts.finished += 1;
                counts.shifts += parse.shifts();
                counts.reductions += parse.reductions();
                let mut named = names.clone();
                let mut slots = BTreeMap::new();
                let mut written = Vec::new();
                for literal in &parsed.literals {
                    let slot = if text_names {
                        literal.written.clone()
                    } else {
                        format!("{SLOT}{}", literal.slot)
                    };
                    named.insert(literal.slot, slot.clone());
                    slots.insert(literal.slot, slot.clone());
                    written.push(WrittenScalar {
                        slot,
                        kind: literal.kind.sort_name().to_string(),
                        written: literal.written.clone(),
                    });
                }
                terms.push(Reading {
                    term: value_ground_term_with_slots(
                        theory,
                        &parsed.term,
                        &named,
                        &slots.keys().copied().collect(),
                        allowance,
                    )?
                    .0,
                    value: parsed.term.clone(),
                    slots,
                    written,
                    literals,
                });
            }
            Stopped::Refused(error) => {
                counts.refused += 1;
                counts.shifts += parse.shifts();
                counts.reductions += parse.reductions();
                if furthest
                    .as_ref()
                    .is_none_or(|kept| reached(&error) > reached(kept))
                {
                    furthest = Some(error);
                }
            }
        }
    }
    if terms.is_empty() {
        return Err(match furthest {
            Some(error) => no_reading(grammar, &error, counts.branches),
            None => "the term's body has no reading".to_string(),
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
    let (mut readings, counts) = fork_readings(
        theory, table, root.0, pieces, holes, names, body, allowance, false,
    )?;
    if let [first, second, ..] = readings.as_slice() {
        let differs = first
            .literals
            .iter()
            .zip(&second.literals)
            .find(|(one, other)| one.0 == other.0 && one.1 != other.1)
            .map(|(one, _)| one.0);
        if let Some(at) = differs {
            let mut sorts: Vec<CategoryId> = readings
                .iter()
                .flat_map(|reading| reading.literals.iter())
                .filter(|(place, _)| *place == at)
                .map(|(_, sort)| *sort)
                .collect();
            sorts.sort();
            sorts.dedup();
            return Err(literal_of_several_sorts(theory.grammar(), at, &sorts));
        }
    }
    let terms: Vec<GroundTerm> = readings
        .iter()
        .map(|reading| reading.term.clone())
        .collect();
    let unsorted: Vec<String> = holes
        .iter()
        .filter(|hole| hole.category.is_none())
        .filter_map(|hole| names.get(&hole.id).cloned())
        .collect();
    let reading = choose_reading(order, choice, root.1, &terms, &unsorted)
        .map_err(|error| error.to_string())?;
    let chosen = readings.swap_remove(reading.index);
    Ok(ForkedReading {
        term: chosen.term,
        sorts: reading.sorts,
        written: chosen.written,
        counts,
    })
}
