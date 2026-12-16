use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mettail_elab::canonical::RhoValue;
use mettail_grammar_core::DynamicValue;
use mettail_oslf_image::{
    generate, Checker, CostSchedule, Engine, Literal, LogicDeclaration, LogicImage, Matching,
    ResolvedLabel, Sorted, SortedCondition, Term, Verdict as Checked, Written,
};
use mettail_rholang_codegen::{
    decode_dynamic_native_label, encode_dynamic_native_label, is_ground_marker_par,
    is_marked_object_label, parse_reflected_tag, reflect_flt_construction, reflect_flt_pattern,
    reflect_ground_term_par, DynamicNativeRef, FltHole, GroundTerm, ReflectedCodecBudget,
    FREE_VAR_REFLECT_LABEL,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::Par;
use models::rust::utils::{new_boundvar_par, new_etuple_par};
use prost::Message;

use super::accounting::cost_accounting::CostAccounting;
use super::accounting::costs::{boolean_and_cost, boolean_or_cost, match_steps_cost, Cost};
use super::accounting::rev_stack::CellStore;
use super::env::Env;
use super::f1r3lang_ddl::theory_tag_label;
use super::f1r3lang_theory_store::{stored_theory, StoredTheory};
use super::guard::{Decide, Decision, Verdict};
use super::matcher::spatial_matcher::{SpatialMatcherContext, StepBudget};
use super::rho_type::{RhoByteArray, RhoList, RhoNumber, RhoString};
use super::substitute::{Substitute, SubstituteTrait};

pub fn logic_declaration() -> LogicDeclaration {
    LogicDeclaration::default()
}

pub struct TheoryLogic {
    pub image: LogicImage,
    pub digest: [u8; 32],
}

pub fn stored_theory_logic(theory: &StoredTheory) -> Result<TheoryLogic, String> {
    let value = RhoValue::from_canonical_bytes(&theory.canonical_value)
        .map_err(|error| error.to_string())?;
    if value.fingerprint() != theory.hash {
        return Err("the stored value does not have the stored hash".to_string());
    }
    let image = generate(&value, &logic_declaration()).map_err(|error| error.to_string())?;
    let digest = image.digest();
    Ok(TheoryLogic { image, digest })
}

const SORTED_CONDITIONS_KEPT: usize = 1024;

type SortedKey = ([u8; 32], Vec<u8>);

#[derive(Default)]
pub struct LogicImages {
    images: Mutex<BTreeMap<[u8; 32], Arc<TheoryLogic>>>,
    sorted: Mutex<BTreeMap<SortedKey, Option<Arc<SortedCondition>>>>,
    builds: AtomicU64,
}

impl LogicImages {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn builds(&self) -> u64 {
        self.builds.load(Ordering::Relaxed)
    }

    pub fn logic(&self, theory: &StoredTheory) -> Result<Arc<TheoryLogic>, String> {
        let mut images = self
            .images
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(logic) = images.get(&theory.hash) {
            return Ok(logic.clone());
        }
        let logic = Arc::new(stored_theory_logic(theory)?);
        self.builds.fetch_add(1, Ordering::Relaxed);
        images.insert(theory.hash, logic.clone());
        Ok(logic)
    }

    pub fn logic_by_hash(
        &self,
        store: &dyn CellStore,
        hash: &[u8; 32],
    ) -> Result<Option<Arc<TheoryLogic>>, String> {
        match stored_theory(store, hash).map_err(|error| error.to_string())? {
            Some(theory) => self.logic(&theory).map(Some),
            None => Ok(None),
        }
    }

    fn sorted(
        &self,
        hash: &[u8; 32],
        logic: &TheoryLogic,
        bytes: &[u8],
    ) -> Option<Arc<SortedCondition>> {
        let key = (*hash, bytes.to_vec());
        let mut sorted = self
            .sorted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(known) = sorted.get(&key) {
            return known.clone();
        }
        let fresh = Written::from_canonical_bytes(bytes)
            .ok()
            .and_then(|written| written.sorted(&logic.image).ok())
            .map(Arc::new);
        if sorted.len() >= SORTED_CONDITIONS_KEPT {
            sorted.clear();
        }
        sorted.insert(key, fresh.clone());
        fresh
    }
}

const LITERAL_WORK: u64 = 1 << 32;
const LITERAL_BYTES: usize = 1 << 28;

fn literal_label(literal: &Literal) -> Option<String> {
    let native = match literal {
        Literal::Boolean(value) => DynamicNativeRef::Boolean(*value),
        Literal::String(text) => DynamicNativeRef::Text(text),
        Literal::Integer(value) => DynamicNativeRef::Integer(*value),
    };
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget =
        ReflectedCodecBudget::new(&mut work, LITERAL_WORK, LITERAL_BYTES, &mut cancelled);
    encode_dynamic_native_label(native, &mut budget).ok()
}

fn label_literal(label: &str) -> Option<Literal> {
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget =
        ReflectedCodecBudget::new(&mut work, LITERAL_WORK, LITERAL_BYTES, &mut cancelled);
    match &decode_dynamic_native_label(label, &mut budget).ok()?? {
        DynamicValue::Text(text) => Some(Literal::String(text.clone())),
        DynamicValue::Integer(value) => Some(Literal::Integer(*value)),
        DynamicValue::Boolean(value) => Some(Literal::Boolean(*value)),
        _ => None,
    }
}

pub fn ground_term(term: &Term) -> Option<GroundTerm> {
    match term {
        Term::Variable(name) => Some(GroundTerm::new(
            FREE_VAR_REFLECT_LABEL,
            vec![GroundTerm::nullary(name.clone())],
        )),
        Term::Apply(label, arguments) => arguments
            .iter()
            .map(ground_term)
            .collect::<Option<Vec<_>>>()
            .map(|arguments| GroundTerm::new(label.clone(), arguments)),
        Term::Literal(literal) => literal_label(literal).map(GroundTerm::nullary),
        Term::Hole | Term::Other { .. } => None,
    }
}

pub fn reflect_term(label: &str, term: &Term) -> Option<Par> {
    ground_term(term).map(|ground| reflect_ground_term_par(&ground, label))
}

fn only_expr(par: &Par) -> Option<&ExprInstance> {
    let alone = par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.unforgeables.is_empty()
        && par.bundles.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.cost_signed_terms.is_empty()
        && par.cost_stacks.is_empty();
    match par.exprs.as_slice() {
        [expr] if alone => expr.expr_instance.as_ref(),
        _ => None,
    }
}

fn tag_of(par: &Par) -> Option<String> {
    let [unforgeable] = par.unforgeables.as_slice() else {
        return None;
    };
    if !par.exprs.is_empty() || !par.sends.is_empty() || !par.receives.is_empty() {
        return None;
    }
    match unforgeable.unf_instance.as_ref()? {
        UnfInstance::GPrivateBody(private) => String::decode(private.id.as_slice()).ok(),
        _ => None,
    }
}

pub fn stored_term(label: &str, par: &Par) -> Option<Term> {
    let ExprInstance::EListBody(list) = only_expr(par)? else {
        return None;
    };
    if list.remainder.is_some() || list.connective_used {
        return None;
    }
    let (head, rest) = list.ps.split_first()?;
    let tag = tag_of(head)?;
    let (theory, constructor) = parse_reflected_tag(&tag)?;
    if theory != label {
        return None;
    }
    let children = match rest.split_first() {
        Some((marker, children))
            if is_marked_object_label(constructor) && is_ground_marker_par(marker, label) =>
        {
            children
        }
        _ if is_marked_object_label(constructor) => return None,
        _ => rest,
    };
    if let Some(literal) = label_literal(constructor) {
        return children.is_empty().then_some(Term::Literal(literal));
    }
    if constructor.starts_with('^') {
        return None;
    }
    children
        .iter()
        .map(|child| stored_term(label, child))
        .collect::<Option<Vec<_>>>()
        .map(|children| Term::Apply(constructor.to_string(), children))
}

pub struct NodeSchedule<'a> {
    pub label: &'a str,
}

fn price(cost: Cost) -> u64 {
    u64::try_from(cost.value).unwrap_or(u64::MAX)
}

impl CostSchedule for NodeSchedule<'_> {
    fn boolean_and(&self) -> u64 {
        price(boolean_and_cost())
    }

    fn boolean_or(&self) -> u64 {
        price(boolean_or_cost())
    }

    fn match_steps(&self, steps: u64) -> u64 {
        match usize::try_from(steps) {
            Ok(steps) => price(match_steps_cost(steps)),
            Err(_) => u64::MAX,
        }
    }

    fn substitution(&self, reduct: &Term) -> u64 {
        match reflect_term(self.label, reduct) {
            Some(stored) => stored.encoded_len() as u64,
            None => u64::MAX,
        }
    }
}

pub struct NodeEngine<'a> {
    pub label: &'a str,
}

fn wildcard_hole(index: usize) -> String {
    format!("_#{index}")
}

fn is_wildcard_hole(name: &str) -> bool {
    name.starts_with("_#")
}

fn number_wildcards(term: &Term, next: &mut usize) -> Term {
    match term {
        Term::Variable(name) if name == "_" => {
            *next += 1;
            Term::Variable(wildcard_hole(*next - 1))
        }
        Term::Apply(label, arguments) => Term::Apply(
            label.clone(),
            arguments
                .iter()
                .map(|argument| number_wildcards(argument, next))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn variables_of<'t>(term: &'t Term, out: &mut Vec<&'t str>) {
    match term {
        Term::Variable(name) => {
            if !out.contains(&name.as_str()) {
                out.push(name);
            }
        }
        Term::Apply(_, arguments) => arguments.iter().for_each(|a| variables_of(a, out)),
        Term::Literal(_) | Term::Hole | Term::Other { .. } => {}
    }
}

impl Engine for NodeEngine<'_> {
    fn match_term(
        &self,
        pattern: &Term,
        subject: &Term,
        bindings: &mut Vec<(String, Term)>,
        step_limit: u64,
    ) -> (Matching, u64) {
        let known = |name: &str| {
            bindings
                .iter()
                .find(|(bound, _)| bound == name)
                .map(|(_, term)| term.clone())
        };
        let pattern = number_wildcards(&pattern.substitute(&known), &mut 0);
        if pattern.repeated_variable().is_some() {
            return (Matching::LimitReached, 0);
        }
        let mut names = Vec::new();
        variables_of(&pattern, &mut names);
        let holes: Vec<FltHole> = names.iter().map(|name| FltHole::new(*name)).collect();
        let (Some(pattern), Some(subject)) =
            (ground_term(&pattern), reflect_term(self.label, subject))
        else {
            return (Matching::LimitReached, 0);
        };
        let Ok(reflected) = reflect_flt_pattern(&pattern, &holes, self.label) else {
            return (Matching::LimitReached, 0);
        };
        if !reflected.linearity_guards.is_empty() {
            return (Matching::LimitReached, 0);
        }
        let limit = usize::try_from(step_limit).unwrap_or(usize::MAX);
        let budget = StepBudget::new(limit);
        let matched = SpatialMatcherContext::with_budget(budget.clone())
            .match_result(&subject, reflected.pattern);
        let steps = (limit - budget.left()) as u64;
        let Some(captured) = matched else {
            return if budget.exhausted() {
                (Matching::LimitReached, steps)
            } else {
                (Matching::Failed, steps)
            };
        };
        let mut found = Vec::with_capacity(reflected.hole_bindings.len());
        for (name, level) in &reflected.hole_bindings {
            if is_wildcard_hole(name) {
                continue;
            }
            let term = captured
                .get(level)
                .and_then(|par| stored_term(self.label, par));
            let Some(term) = term else {
                return (Matching::LimitReached, steps);
            };
            found.push((name.clone(), term));
        }
        bindings.extend(found);
        (Matching::Matched, steps)
    }

    fn substitute(&self, template: &Term, bindings: &[(String, Term)]) -> Option<Term> {
        let mut names = Vec::new();
        variables_of(template, &mut names);
        let count = names.len();
        let mut fills = BTreeMap::new();
        let mut env = Env::new();
        for (index, name) in names.iter().enumerate() {
            let (_, value) = bindings.iter().find(|(bound, _)| bound == name)?;
            let bound = i32::try_from(count - 1 - index).ok()?;
            fills.insert(
                (*name).to_string(),
                new_boundvar_par(bound, Vec::new(), false),
            );
            env = env.put(reflect_term(self.label, value)?);
        }
        let template =
            reflect_flt_construction(&ground_term(template)?, &fills, self.label).ok()?;
        let substitute = Substitute {
            cost: CostAccounting::empty_cost(),
        };
        let reduct = substitute.substitute(template, 0, &env).ok()?;
        stored_term(self.label, &reduct)
    }
}

pub fn unserved(image: &LogicImage, condition: &SortedCondition) -> Option<String> {
    fn pattern(term: &Term, what: &str) -> Option<String> {
        if let Some(name) = term.repeated_variable() {
            return Some(format!("{what} `{term}`: the variable {name} occurs twice"));
        }
        ground_term(term)
            .is_none()
            .then(|| format!("{what} `{term}`: not a first-order term"))
    }
    fn walk(image: &LogicImage, condition: &Sorted) -> Option<String> {
        match condition {
            Sorted::True => None,
            Sorted::Not(body) => walk(image, body),
            Sorted::And(left, right) | Sorted::Or(left, right) | Sorted::Implies(left, right) => {
                walk(image, left).or_else(|| walk(image, right))
            }
            Sorted::Construct { arguments, .. } => {
                arguments.iter().find_map(|argument| walk(image, argument))
            }
            Sorted::Pattern { term, .. } => pattern(term, "the pattern"),
            Sorted::Diamond { label, body } => {
                let rules = match label {
                    ResolvedLabel::Context { instances, .. } => {
                        instances.iter().find_map(|instance| {
                            let schema = &image.schemata[instance.schema];
                            let rule = &image.rules[schema.rule];
                            pattern(
                                &schema.pattern,
                                &format!("the schema of rule {}", rule.name),
                            )
                            .or_else(|| {
                                ground_term(&rule.right)
                                    .is_none()
                                    .then(|| format!("the right side of rule {}", rule.name))
                            })
                        })
                    }
                    ResolvedLabel::Tau { .. } => image
                        .rules
                        .iter()
                        .filter(|rule| rule.withheld.is_none())
                        .find_map(|rule| {
                            pattern(&rule.left, &format!("the left side of rule {}", rule.name))
                                .or_else(|| {
                                    ground_term(&rule.right)
                                        .is_none()
                                        .then(|| format!("the right side of rule {}", rule.name))
                                })
                        }),
                };
                rules.or_else(|| walk(image, body))
            }
        }
    }
    walk(image, &condition.condition)
}

pub const WHERE_GUARD_TAG: &str = "mettail-oslf-where/1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhereGuard {
    pub theory: [u8; 32],
    pub image: [u8; 32],
    pub subject: usize,
    pub captures: Vec<(String, usize)>,
    pub written: Vec<u8>,
}

impl WhereGuard {
    pub fn to_par(&self) -> Par {
        let index = |index: usize| RhoNumber::create_par(index as i64);
        new_etuple_par(vec![
            RhoString::create_par(WHERE_GUARD_TAG.to_string()),
            RhoByteArray::create_par(self.theory.to_vec()),
            RhoByteArray::create_par(self.image.to_vec()),
            index(self.subject),
            RhoList::create_par(
                self.captures
                    .iter()
                    .map(|(name, at)| {
                        new_etuple_par(vec![RhoString::create_par(name.clone()), index(*at)])
                    })
                    .collect(),
            ),
            RhoByteArray::create_par(self.written.clone()),
        ])
    }
}

fn tuple(par: &Par) -> Option<&[Par]> {
    match only_expr(par)? {
        ExprInstance::ETupleBody(tuple) => Some(tuple.ps.as_slice()),
        _ => None,
    }
}

fn index_of(par: &Par) -> Option<usize> {
    RhoNumber::unapply(par).and_then(|index| usize::try_from(index).ok())
}

pub fn is_where_guard(guard: &Par) -> bool {
    tuple(guard)
        .and_then(|parts| parts.first())
        .and_then(RhoString::unapply)
        .is_some_and(|tag| tag == WHERE_GUARD_TAG)
}

pub fn recognise(guard: &Par) -> Option<WhereGuard> {
    let [tag, theory, image, subject, captures, written] = tuple(guard)? else {
        return None;
    };
    if RhoString::unapply(tag)? != WHERE_GUARD_TAG {
        return None;
    }
    let captures = RhoList::unapply(captures)?
        .iter()
        .map(|capture| match tuple(capture)? {
            [name, at] => Some((RhoString::unapply(name)?, index_of(at)?)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let read = WhereGuard {
        theory: RhoByteArray::unapply(theory)?.try_into().ok()?,
        image: RhoByteArray::unapply(image)?.try_into().ok()?,
        subject: index_of(subject)?,
        captures,
        written: RhoByteArray::unapply(written)?,
    };
    (&read.to_par() == guard).then_some(read)
}

pub struct Formulae<'a> {
    pub store: &'a dyn CellStore,
    pub images: &'a LogicImages,
}

fn no_decision() -> Decision {
    Decision {
        verdict: Verdict::Undecided,
        cost: Cost::create(0, "where condition"),
    }
}

pub struct Resolved {
    pub label: String,
    pub logic: Arc<TheoryLogic>,
    pub condition: Arc<SortedCondition>,
    pub subject: Term,
    pub captures: Vec<(String, Term)>,
}

impl Formulae<'_> {
    pub fn resolve(&self, guard: &Par, candidate: &[Par]) -> Option<Resolved> {
        let guard = recognise(guard)?;
        let logic = self
            .images
            .logic_by_hash(self.store, &guard.theory)
            .ok()??;
        if logic.digest != guard.image {
            return None;
        }
        let condition = self.images.sorted(&guard.theory, &logic, &guard.written)?;
        if unserved(&logic.image, &condition).is_some() {
            return None;
        }
        let label = theory_tag_label(&guard.theory);
        let term = |index: usize| stored_term(&label, candidate.get(index)?);
        let subject = term(guard.subject)?;
        let captures = guard
            .captures
            .iter()
            .map(|(name, index)| Some((name.clone(), term(*index)?)))
            .collect::<Option<Vec<_>>>()?;
        Some(Resolved {
            label,
            logic,
            condition,
            subject,
            captures,
        })
    }
}

impl Decide for Formulae<'_> {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: &Cost) -> Decision {
        let Some(resolved) = self.resolve(condition, candidate) else {
            return no_decision();
        };
        let schedule = NodeSchedule {
            label: &resolved.label,
        };
        let engine = NodeEngine {
            label: &resolved.label,
        };
        let checker = Checker {
            schedule: &schedule,
            engine: &engine,
        };
        let budget = u64::try_from(budget.value).unwrap_or(0);
        let (verdict, cost) = checker.check(
            &resolved.logic.image,
            &resolved.condition,
            &resolved.subject,
            &resolved.captures,
            budget,
        );
        Decision {
            verdict: match verdict {
                Checked::Holds => Verdict::Holds,
                Checked::DoesNotHold => Verdict::DoesNotHold,
                Checked::Undecided => Verdict::Undecided,
            },
            cost: Cost::create(i64::try_from(cost).unwrap_or(i64::MAX), "where condition"),
        }
    }
}
