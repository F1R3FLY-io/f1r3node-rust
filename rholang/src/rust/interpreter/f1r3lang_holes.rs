use std::collections::{BTreeMap, BTreeSet};

use mettail_elab::canonical::RhoValue;
use mettail_grammar_core::CategoryId;
use mettail_rholang_codegen::{GroundTerm, FREE_VAR_REFLECT_LABEL};

use super::f1r3lang_ddl::{
    InstalledTheory, ReflectionAllowance, RuntimeTemplateHole, RuntimeTemplatePiece,
};
use super::f1r3lang_theory_store::StoredTheory;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SortOrder {
    arguments: BTreeMap<String, Vec<String>>,
    below: BTreeSet<(String, String)>,
}

fn sort_name(value: &RhoValue) -> String {
    match value {
        RhoValue::String(name) => name.clone(),
        RhoValue::List(parts) => parts.iter().map(sort_name).collect::<Vec<_>>().join(" "),
        other => format!("{other:?}"),
    }
}

impl SortOrder {
    pub fn of_theory(theory: &StoredTheory) -> Result<SortOrder, String> {
        let value = RhoValue::from_canonical_bytes(&theory.canonical_value)
            .map_err(|error| error.to_string())?;
        Ok(Self::of_value(&value))
    }

    pub fn of_value(language: &RhoValue) -> SortOrder {
        let mut order = SortOrder::default();
        let RhoValue::Map(language) = language else {
            return order;
        };
        let Some(RhoValue::List(terms)) = language.get("terms") else {
            return order;
        };
        for term in terms {
            let RhoValue::Map(term) = term else { continue };
            let (Some(RhoValue::String(label)), Some(RhoValue::String(category))) =
                (term.get("label"), term.get("category"))
            else {
                continue;
            };
            let parameters: Vec<(String, String)> = match term.get("context") {
                Some(RhoValue::List(context)) => context
                    .iter()
                    .filter_map(|entry| match entry {
                        RhoValue::List(parts) => match parts.as_slice() {
                            [RhoValue::String(kind), RhoValue::String(name), sort]
                                if kind == "param" =>
                            {
                                Some((name.clone(), sort_name(sort)))
                            }
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            if let ([(name, sort)], Some(RhoValue::List(syntax))) =
                (parameters.as_slice(), term.get("syntax"))
            {
                let bare = matches!(syntax.as_slice(), [RhoValue::String(only)] if only == name);
                if bare && sort != category {
                    order.below.insert((sort.clone(), category.clone()));
                }
            }
            order.arguments.insert(
                label.clone(),
                parameters.into_iter().map(|(_, sort)| sort).collect(),
            );
        }
        loop {
            let more: Vec<(String, String)> = order
                .below
                .iter()
                .flat_map(|(low, middle)| {
                    order
                        .below
                        .iter()
                        .filter(move |(from, _)| from == middle)
                        .map(move |(_, high)| (low.clone(), high.clone()))
                })
                .filter(|pair| !order.below.contains(pair))
                .collect();
            if more.is_empty() {
                return order;
            }
            order.below.extend(more);
        }
    }

    pub fn is_below(&self, low: &str, high: &str) -> bool {
        low == high || self.below.contains(&(low.to_string(), high.to_string()))
    }

    pub fn injections(&self) -> Vec<(String, String)> {
        self.below.iter().cloned().collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoleChoice {
    #[default]
    MostGeneral,
    MostSpecific,
}

pub fn hole_choice() -> HoleChoice {
    HoleChoice::MostGeneral
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleError {
    NoReading,
    NoSingleReading {
        hole: String,
        sorts: Vec<String>,
        choice: HoleChoice,
    },
}

impl std::fmt::Display for HoleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HoleError::NoReading => write!(f, "the template has no reading"),
            HoleError::NoSingleReading {
                hole,
                sorts,
                choice,
            } => {
                let wanted = match choice {
                    HoleChoice::MostGeneral => "most general",
                    HoleChoice::MostSpecific => "most specific",
                };
                write!(
                    f,
                    "the hole {hole} can be read at the sorts {} and none of them is the {wanted}; write its sort",
                    sorts.join(", ")
                )
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub index: usize,
    pub sorts: BTreeMap<String, String>,
}

const DYNAMIC_COLLECTION: &str = "^dynamic-";

fn hole_sorts(
    order: &SortOrder,
    term: &GroundTerm,
    expected: Option<&str>,
    out: &mut BTreeMap<String, String>,
) {
    if term.constructor == FREE_VAR_REFLECT_LABEL {
        if let ([name], Some(sort)) = (term.children.as_slice(), expected) {
            out.entry(name.constructor.clone())
                .or_insert_with(|| sort.to_string());
        }
        return;
    }
    if term.constructor.starts_with(DYNAMIC_COLLECTION) {
        let parts: Vec<&str> = expected
            .map(str::split_whitespace)
            .into_iter()
            .flatten()
            .collect();
        match parts.as_slice() {
            [_, element] => {
                for child in &term.children {
                    hole_sorts(order, child, Some(element), out);
                }
            }
            [_, key, value] => {
                for entry in &term.children {
                    match entry.children.as_slice() {
                        [left, right] if entry.constructor != FREE_VAR_REFLECT_LABEL => {
                            hole_sorts(order, left, Some(key), out);
                            hole_sorts(order, right, Some(value), out);
                        }
                        _ => hole_sorts(order, entry, None, out),
                    }
                }
            }
            _ => {
                for child in &term.children {
                    hole_sorts(order, child, None, out);
                }
            }
        }
        return;
    }
    let arguments = order.arguments.get(&term.constructor);
    for (index, child) in term.children.iter().enumerate() {
        let sort = arguments
            .and_then(|sorts| sorts.get(index))
            .map(String::as_str);
        hole_sorts(order, child, sort, out);
    }
}

pub fn choose_reading(
    order: &SortOrder,
    choice: HoleChoice,
    root_sort: &str,
    readings: &[GroundTerm],
    holes: &[String],
) -> Result<Reading, HoleError> {
    let mut distinct: Vec<(usize, BTreeMap<String, String>)> = Vec::new();
    for (index, reading) in readings.iter().enumerate() {
        if readings[..index].contains(reading) {
            continue;
        }
        let mut sorts = BTreeMap::new();
        hole_sorts(order, reading, Some(root_sort), &mut sorts);
        distinct.push((index, sorts));
    }
    if distinct.is_empty() {
        return Err(HoleError::NoReading);
    }
    let mut top = BTreeMap::new();
    for hole in holes {
        let taken: BTreeSet<&String> = distinct
            .iter()
            .filter_map(|(_, sorts)| sorts.get(hole))
            .collect();
        let extreme: Vec<&String> = taken
            .iter()
            .filter(|one| {
                taken.iter().all(|other| match choice {
                    HoleChoice::MostGeneral => order.is_below(other, one),
                    HoleChoice::MostSpecific => order.is_below(one, other),
                })
            })
            .copied()
            .collect();
        match extreme.as_slice() {
            [sort] => {
                top.insert(hole.clone(), (*sort).clone());
            }
            [] if taken.is_empty() => {}
            _ => {
                return Err(HoleError::NoSingleReading {
                    hole: hole.clone(),
                    sorts: taken.into_iter().cloned().collect(),
                    choice,
                })
            }
        }
    }
    let at_top = |sorts: &BTreeMap<String, String>| {
        top.iter().all(|(hole, sort)| sorts.get(hole) == Some(sort))
    };
    let mut chosen = distinct.iter().filter(|(_, sorts)| at_top(sorts));
    match (chosen.next(), chosen.next()) {
        (Some((index, sorts)), None) => Ok(Reading {
            index: *index,
            sorts: sorts.clone(),
        }),
        _ => {
            let hole = holes.first().cloned().unwrap_or_default();
            let sorts = distinct
                .iter()
                .filter_map(|(_, sorts)| sorts.get(&hole).cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            Err(HoleError::NoSingleReading {
                hole,
                sorts,
                choice,
            })
        }
    }
}

pub struct TemplateReading {
    pub term: GroundTerm,
    pub sorts: BTreeMap<String, String>,
    pub written: Vec<super::f1r3lang_ground::WrittenScalar>,
}

pub fn read_template(
    theory: &InstalledTheory,
    order: &SortOrder,
    choice: HoleChoice,
    root: (CategoryId, &str),
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
) -> Result<TemplateReading, String> {
    let table = theory.term_table()?;
    let reading = super::f1r3lang_forks::read_template_forked(
        theory, table, order, choice, root, pieces, holes, names, body, allowance,
    )?;
    Ok(TemplateReading {
        term: reading.term,
        sorts: reading.sorts,
        written: reading.written,
    })
}
