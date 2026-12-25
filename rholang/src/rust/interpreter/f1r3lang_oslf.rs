use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use mettail_elab::canonical::RhoValue;
use mettail_grammar_core::{CategoryId, DynamicValue, GrammarCoreV1, SyntaxItem};
use mettail_oslf_image::{
    Comparator,
    generate, Cause, Checker, Condition, CostSchedule, Engine, Label, Literal, LogicDeclaration,
    LogicImage, Matching, ResolvedLabel, Sort, Sorted, SortedCondition, Term, TypedVariable,
    Verdict as Checked, Written,
};
use mettail_rholang_codegen::{
    decode_dynamic_native_label, encode_dynamic_native_label, is_ground_marker_par,
    is_marked_object_label, parse_reflected_tag, reflect_flt_construction, reflect_flt_pattern,
    reflect_ground_term_par, DynamicNativeRef, FltHole, GroundTerm, ReflectedCodecBudget,
    FREE_VAR_REFLECT_LABEL,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{
    new_boundvar_par, new_elist_par, new_etuple_expr, new_etuple_par, union,
};
use prost::Message;
use rspace_plus_plus::rspace::guard_pass::{GuardVerdict, GuardWork};
use rspace_plus_plus::rspace::hot_store::HotStore;

use super::accounting::cost_accounting::CostAccounting;
use super::accounting::costs::{
    boolean_and_cost, boolean_or_cost, comparison_cost, equality_check_cost, match_steps_cost, Cost,
};
use super::accounting::rev_stack::{CellStore, HotStoreCells};
use super::env::Env;
use super::f1r3lang_ddl::{
    category, theory_tag_label, InstalledTheory, ReflectionAllowance, RuntimeTemplateHole,
    RuntimeTemplatePiece,
};
use super::f1r3lang_ground::{
    collection_term, collections_final, leaf_term, term_scalar, value_leaves, written_with, Processes,
    PROCESS_LABEL, SCALAR_LABEL,
};
use super::f1r3lang_holes::{hole_choice, read_template, SortOrder, TemplateReading};
use super::f1r3lang_theory_store::{stored_theory, StoredTheory};
use super::guard::{self, Decide, Decision, Expressions, Verdict};
use super::matcher::spatial_matcher::{SpatialMatcherContext, StepBudget};
use super::rho_type::{RhoByteArray, RhoList, RhoNumber, RhoString};
use super::substitute::{Substitute, SubstituteTrait};

pub fn logic_declaration() -> LogicDeclaration {
    LogicDeclaration::default()
}

pub struct TheoryLogic {
    pub image: LogicImage,
    pub digest: [u8; 32],
    pub order: SortOrder,
}

pub fn stored_theory_logic(theory: &StoredTheory) -> Result<TheoryLogic, String> {
    let value = RhoValue::from_canonical_bytes(&theory.canonical_value)
        .map_err(|error| error.to_string())?;
    if value.fingerprint() != theory.hash {
        return Err("the stored value does not have the stored hash".to_string());
    }
    let image = generate(&value, &logic_declaration()).map_err(|error| error.to_string())?;
    let digest = image.digest();
    let order = SortOrder::of_value(&value);
    Ok(TheoryLogic {
        image,
        digest,
        order,
    })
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
    reflect_term_with(label, term, None)
}

pub fn reflect_term_with(label: &str, term: &Term, processes: Option<&Processes>) -> Option<Par> {
    ground_term(term).map(|ground| {
        collections_final(
            label,
            value_leaves(label, reflect_ground_term_par(&ground, label), processes),
        )
    })
}

fn reflect_value(label: &str, term: &Term, processes: &Processes) -> Option<Par> {
    match term {
        Term::Literal(_) => term_scalar(term),
        Term::Apply(constructor, _)
            if constructor.starts_with(SCALAR_LABEL) || constructor == PROCESS_LABEL =>
        {
            written_with(label, term, Some(processes))
        }
        _ => reflect_term_with(label, term, Some(processes)),
    }
}

fn read_value(label: &str, par: &Par, processes: &Processes) -> Option<Term> {
    if let Some(leaf) = leaf_term(label, par, processes) {
        return Some(leaf);
    }
    let stored = |element: &Par| stored_term_with(label, element, processes);
    match collection_term(label, par, processes, &stored) {
        Some(read) => read,
        None => stored(par),
    }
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
    stored_term_with(label, par, &Processes::default())
}

pub fn stored_term_with(label: &str, par: &Par, processes: &Processes) -> Option<Term> {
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
        .map(|child| read_value(label, child, processes))
        .collect::<Option<Vec<_>>>()
        .map(|children| Term::Apply(constructor.to_string(), children))
}

pub struct NodeSchedule<'a> {
    pub label: &'a str,
    pub processes: &'a Processes,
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

    fn comparison(&self, _comparator: Comparator, _left: &Term, _right: &Term) -> u64 {
        price(comparison_cost())
    }

    fn substitution(&self, reduct: &Term) -> u64 {
        match reflect_term_with(self.label, reduct, Some(self.processes)) {
            Some(stored) => stored.encoded_len() as u64,
            None => u64::MAX,
        }
    }
}

pub struct NodeEngine<'a> {
    pub label: &'a str,
    pub processes: &'a Processes,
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

struct TemplateEngine<'a> {
    node: NodeEngine<'a>,
    templates: Vec<*const Term>,
}

fn templates_of(condition: &Sorted, templates: &mut Vec<*const Term>) {
    match condition {
        Sorted::True | Sorted::Compare { .. } => {}
        Sorted::Not(inner) | Sorted::Diamond { body: inner, .. } => templates_of(inner, templates),
        Sorted::And(left, right) | Sorted::Or(left, right) | Sorted::Implies(left, right) => {
            templates_of(left, templates);
            templates_of(right, templates);
        }
        Sorted::Construct { arguments, .. } => arguments
            .iter()
            .for_each(|argument| templates_of(argument, templates)),
        Sorted::Pattern { term, .. } => templates.push(term),
    }
}

impl Engine for TemplateEngine<'_> {
    fn match_term(
        &self,
        pattern: &Term,
        subject: &Term,
        bindings: &mut Vec<(String, Term)>,
        step_limit: u64,
    ) -> (Matching, u64) {
        let template = self
            .templates
            .iter()
            .any(|template| std::ptr::eq(*template, pattern));
        self.node
            .matching(pattern, subject, bindings, step_limit, template)
    }

    fn substitute(&self, template: &Term, bindings: &[(String, Term)]) -> Option<Term> {
        self.node.substitute(template, bindings)
    }

    fn compare(
        &self,
        comparator: Comparator,
        left: &Term,
        right: &Term,
    ) -> mettail_oslf_image::Comparison {
        self.node.compare(comparator, left, right)
    }
}

impl NodeEngine<'_> {
    fn matching(
        &self,
        pattern: &Term,
        subject: &Term,
        bindings: &mut Vec<(String, Term)>,
        step_limit: u64,
        template: bool,
    ) -> (Matching, u64) {
        let known = |name: &str| {
            bindings
                .iter()
                .find(|(bound, _)| bound == name)
                .map(|(_, term)| term.clone())
        };
        let pattern = number_wildcards(&pattern.substitute(&known), &mut 0);
        if pattern.repeated_variable().is_some() {
            return (Matching::Unserved, 0);
        }
        let mut names = Vec::new();
        variables_of(&pattern, &mut names);
        let holes: Vec<FltHole> = names.iter().map(|name| FltHole::new(*name)).collect();
        let (Some(pattern), Some(subject)) = (
            ground_term(&pattern),
            reflect_term_with(self.label, subject, Some(self.processes)),
        ) else {
            return (Matching::Unserved, 0);
        };
        let Ok(mut reflected) = reflect_flt_pattern(&pattern, &holes, self.label) else {
            return (Matching::Unserved, 0);
        };
        reflected.pattern = collections_final(
            self.label,
            value_leaves(self.label, reflected.pattern, Some(self.processes)),
        );
        if !reflected.linearity_guards.is_empty() {
            return (Matching::Unserved, 0);
        }
        let limit = usize::try_from(step_limit).unwrap_or(usize::MAX);
        let compared = (template && !reflected.pattern.connective_used).then(|| {
            usize::try_from(equality_check_cost(&subject, &reflected.pattern).value)
                .unwrap_or(usize::MAX)
        });
        if compared.is_some_and(|compared| compared > limit) {
            return (Matching::LimitReached, limit as u64);
        }
        let budget = StepBudget::new(limit);
        let matched = SpatialMatcherContext::with_budget(budget.clone())
            .match_result(&subject, reflected.pattern);
        let steps = compared.unwrap_or(limit - budget.left()) as u64;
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
                .and_then(|par| read_value(self.label, par, self.processes));
            let Some(term) = term else {
                return (Matching::Unserved, steps);
            };
            found.push((name.clone(), term));
        }
        bindings.extend(found);
        (Matching::Matched, steps)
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
        self.matching(pattern, subject, bindings, step_limit, false)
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
            env = env.put(reflect_value(self.label, value, self.processes)?);
        }
        let template = collections_final(
            self.label,
            value_leaves(
                self.label,
                reflect_flt_construction(&ground_term(template)?, &fills, self.label).ok()?,
                Some(self.processes),
            ),
        );
        let substitute = Substitute {
            cost: CostAccounting::empty_cost(), matches_as_reduced: false };
        let reduct = substitute.substitute(template, 0, &env).ok()?;
        read_value(self.label, &reduct, self.processes)
    }
}

pub const MIXED_GUARD: &str =
    "mixed guard: a guard is either one where-condition, `x matches (cond)`, or an expression; \
     a where-condition with connectives is written with parentheses, `x matches (a and b)`, \
     and is not combined with an expression";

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
            Sorted::Compare { .. } => Some(MIXED_GUARD.to_string()),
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
            where_guard_tag(),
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

pub fn where_guard_tag() -> Par {
    GPrivateBuilder::new_par_from_string(WHERE_GUARD_TAG.to_string())
}

pub fn is_where_guard(guard: &Par) -> bool {
    tuple(guard)
        .and_then(|parts| parts.first())
        .is_some_and(|tag| tag == &where_guard_tag())
}

pub fn recognise(guard: &Par) -> Option<WhereGuard> {
    let [tag, theory, image, subject, captures, written] = tuple(guard)? else {
        return None;
    };
    if tag != &where_guard_tag() {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Arrival(usize),
    Earlier(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReachingGuard {
    pub theory: [u8; 32],
    pub image: [u8; 32],
    pub subject: Slot,
    pub captures: Vec<(String, Slot)>,
    pub written: Vec<u8>,
    pub earlier: Vec<Par>,
}

impl ReachingGuard {
    pub fn to_par(&self) -> Par {
        let slot = |slot: Slot| {
            RhoNumber::create_par(match slot {
                Slot::Arrival(index) => index as i64,
                Slot::Earlier(index) => -(index as i64) - 1,
            })
        };
        let free = self.earlier.iter().fold(Vec::new(), |free, value| {
            union(free, value.locally_free.clone())
        });
        let parts = vec![
            where_guard_tag(),
            RhoByteArray::create_par(self.theory.to_vec()),
            RhoByteArray::create_par(self.image.to_vec()),
            slot(self.subject),
            RhoList::create_par(
                self.captures
                    .iter()
                    .map(|(name, at)| {
                        new_etuple_par(vec![RhoString::create_par(name.clone()), slot(*at)])
                    })
                    .collect(),
            ),
            RhoByteArray::create_par(self.written.clone()),
            new_elist_par(
                self.earlier.clone(),
                free.clone(),
                false,
                None,
                free.clone(),
                false,
            ),
        ];
        Par {
            locally_free: free.clone(),
            exprs: vec![new_etuple_expr(parts, free, false)],
            ..Par::default()
        }
    }
}

fn slot_of(par: &Par) -> Option<Slot> {
    let number = RhoNumber::unapply(par)?;
    Some(if number >= 0 {
        Slot::Arrival(usize::try_from(number).ok()?)
    } else {
        Slot::Earlier(usize::try_from(-(number + 1)).ok()?)
    })
}

pub fn recognise_reaching(guard: &Par) -> Option<ReachingGuard> {
    if let Some(plain) = recognise(guard) {
        return Some(ReachingGuard {
            theory: plain.theory,
            image: plain.image,
            subject: Slot::Arrival(plain.subject),
            captures: plain
                .captures
                .into_iter()
                .map(|(name, index)| (name, Slot::Arrival(index)))
                .collect(),
            written: plain.written,
            earlier: Vec::new(),
        });
    }
    let [tag, theory, image, subject, captures, written, earlier] = tuple(guard)? else {
        return None;
    };
    if tag != &where_guard_tag() {
        return None;
    }
    let earlier = match only_expr(earlier)? {
        ExprInstance::EListBody(list) if list.remainder.is_none() => list.ps.clone(),
        _ => return None,
    };
    let captures = RhoList::unapply(captures)?
        .iter()
        .map(|capture| match tuple(capture)? {
            [name, at] => Some((RhoString::unapply(name)?, slot_of(at)?)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let read = ReachingGuard {
        theory: RhoByteArray::unapply(theory)?.try_into().ok()?,
        image: RhoByteArray::unapply(image)?.try_into().ok()?,
        subject: slot_of(subject)?,
        captures,
        written: RhoByteArray::unapply(written)?,
        earlier,
    };
    let within = |slot: &Slot| match slot {
        Slot::Arrival(_) => true,
        Slot::Earlier(index) => *index < read.earlier.len(),
    };
    let placed = within(&read.subject) && read.captures.iter().all(|(_, slot)| within(slot));
    (placed && !read.earlier.is_empty()).then_some(read)
}

pub fn reaching_back(guard: &Par, arity: usize, earlier: &[Par]) -> Option<Par> {
    let plain = recognise(guard)?;
    let mut used: Vec<usize> = Vec::new();
    let mut slot = |index: usize| {
        if index < arity {
            return Slot::Arrival(index);
        }
        let at = index - arity;
        Slot::Earlier(used.iter().position(|seen| *seen == at).unwrap_or_else(|| {
            used.push(at);
            used.len() - 1
        }))
    };
    let subject = slot(plain.subject);
    let captures = plain
        .captures
        .into_iter()
        .map(|(name, index)| (name, slot(index)))
        .collect();
    if used.is_empty() {
        return Some(guard.clone());
    }
    let earlier = used
        .iter()
        .map(|at| earlier.get(*at).cloned())
        .collect::<Option<Vec<_>>>()?;
    Some(
        ReachingGuard {
            theory: plain.theory,
            image: plain.image,
            subject,
            captures,
            written: plain.written,
            earlier,
        }
        .to_par(),
    )
}

pub struct Formulae<'a> {
    pub store: &'a dyn CellStore,
    pub images: &'a LogicImages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    Guard,
    Theory,
    Image,
    Condition,
    Engine,
    Candidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhereCause {
    Unresolved(Unresolved),
    Checker(Cause),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhereVerdict {
    Holds,
    DoesNotHold,
    Undecided(WhereCause),
}

pub struct Resolved {
    pub label: String,
    pub logic: Arc<TheoryLogic>,
    pub condition: Arc<SortedCondition>,
    pub subject: Term,
    pub captures: Vec<(String, Term)>,
    pub processes: Processes,
}

impl Formulae<'_> {
    pub fn resolve(&self, guard: &Par, candidate: &[Par]) -> Result<Resolved, Unresolved> {
        let guard = recognise_reaching(guard).ok_or(Unresolved::Guard)?;
        let logic = self
            .images
            .logic_by_hash(self.store, &guard.theory)
            .ok()
            .flatten()
            .ok_or(Unresolved::Theory)?;
        if logic.digest != guard.image {
            return Err(Unresolved::Image);
        }
        let condition = self
            .images
            .sorted(&guard.theory, &logic, &guard.written)
            .ok_or(Unresolved::Condition)?;
        if unserved(&logic.image, &condition).is_some() {
            return Err(Unresolved::Engine);
        }
        let label = theory_tag_label(&guard.theory);
        let processes = Processes::default();
        let term = |slot: Slot| {
            match slot {
                Slot::Arrival(index) => candidate.get(index),
                Slot::Earlier(index) => guard.earlier.get(index),
            }
            .and_then(|par| stored_term_with(&label, par, &processes))
            .ok_or(Unresolved::Candidate)
        };
        let subject = term(guard.subject)?;
        let captures = guard
            .captures
            .iter()
            .map(|(name, index)| Ok((name.clone(), term(*index)?)))
            .collect::<Result<Vec<_>, Unresolved>>()?;
        Ok(Resolved {
            label,
            logic,
            condition,
            subject,
            captures,
            processes,
        })
    }

    pub fn check(&self, guard: &Par, candidate: &[Par], budget: &Cost) -> (WhereVerdict, i64) {
        let resolved = match self.resolve(guard, candidate) {
            Ok(resolved) => resolved,
            Err(unresolved) => {
                return (
                    WhereVerdict::Undecided(WhereCause::Unresolved(unresolved)),
                    0,
                )
            }
        };
        let schedule = NodeSchedule {
            label: &resolved.label,
            processes: &resolved.processes,
        };
        let mut templates = Vec::new();
        templates_of(&resolved.condition.condition, &mut templates);
        let engine = TemplateEngine {
            node: NodeEngine {
                label: &resolved.label,
                processes: &resolved.processes,
            },
            templates,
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
        let verdict = match verdict {
            Checked::Holds => WhereVerdict::Holds,
            Checked::DoesNotHold => WhereVerdict::DoesNotHold,
            Checked::Undecided(cause) => WhereVerdict::Undecided(WhereCause::Checker(cause)),
        };
        (verdict, i64::try_from(cost).unwrap_or(i64::MAX))
    }
}

impl Decide for Formulae<'_> {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: &Cost) -> Decision {
        let (verdict, cost) = self.check(condition, candidate, budget);
        Decision {
            verdict: match verdict {
                WhereVerdict::Holds => Verdict::Holds,
                WhereVerdict::Undecided(WhereCause::Checker(Cause::Budget)) => Verdict::Undecided,
                WhereVerdict::DoesNotHold | WhereVerdict::Undecided(_) => Verdict::DoesNotHold,
            },
            cost: Cost::create(cost, "where condition"),
        }
    }
}

pub struct Guards<'a> {
    pub expressions: Expressions,
    pub formulae: Formulae<'a>,
}

impl<'a> Guards<'a> {
    pub fn of_continuation(
        continuation: &TaggedContinuation,
        store: &'a dyn CellStore,
        images: &'a LogicImages,
    ) -> Self {
        Guards {
            expressions: Expressions::of_continuation(continuation),
            formulae: Formulae { store, images },
        }
    }
}

impl Decide for Guards<'_> {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: &Cost) -> Decision {
        if is_where_guard(condition) {
            self.formulae.decide(condition, candidate, budget)
        } else {
            self.expressions.decide(condition, candidate, budget)
        }
    }
}

tokio::task_local! {
    static CELLS: Option<HotStoreCells>;
}

static IMAGES: LazyLock<LogicImages> = LazyLock::new(LogicImages::new);

type Cells = Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>;

pub async fn with_cells<F: Future>(cells: Option<Cells>, operation: F) -> F::Output {
    CELLS.scope(cells.map(HotStoreCells), operation).await
}

fn receive_name(continuation: &TaggedContinuation) -> String {
    let id = match continuation.tagged_cont.as_ref() {
        Some(TaggedCont::ParBody(body)) => body.random_state.clone(),
        Some(TaggedCont::ScalaBodyRef(reference)) => reference.to_be_bytes().to_vec(),
        None => Vec::new(),
    };
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn decide(
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: &Cost,
) -> Option<Decision> {
    let in_scope = CELLS
        .try_with(|cells| {
            cells.as_ref().map(|cells| {
                guard::decide_by(
                    &Guards::of_continuation(continuation, cells, &IMAGES),
                    continuation,
                    matched,
                    budget,
                )
            })
        })
        .ok()
        .flatten();
    if let Some(decision) = in_scope {
        return decision;
    }
    let is_where =
        guard::of_continuation(continuation).is_some_and(|guard| is_where_guard(guard.condition));
    if is_where {
        let receive = receive_name(continuation);
        tracing::error!(
            receive = %receive,
            "{WHERE_WITHOUT_CELLS} {receive}"
        );
        debug_assert!(false, "{WHERE_WITHOUT_CELLS} {receive}");
    }
    guard::decide(continuation, matched, budget)
}

pub const WHERE_WITHOUT_CELLS: &str =
    "a where-guard was decided with no theory store in scope, for the receive";

pub fn work(
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: i64,
) -> Option<GuardWork> {
    if !guard::charges(continuation) {
        return None;
    }
    let decision = decide(continuation, matched, &Cost::create(budget, "guard budget"))?;
    Some(GuardWork {
        verdict: match decision.verdict {
            Verdict::Holds => GuardVerdict::Holds,
            Verdict::DoesNotHold => GuardVerdict::DoesNotHold,
            Verdict::Undecided => GuardVerdict::Undecided,
        },
        phlo: decision.cost.value,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceMatches {
    pub subject: String,
    pub condition: SurfaceCondition,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceCondition {
    True(Span),
    Not(Box<SurfaceCondition>, Span),
    And(Box<SurfaceCondition>, Box<SurfaceCondition>, Span),
    Or(Box<SurfaceCondition>, Box<SurfaceCondition>, Span),
    Implies(Box<SurfaceCondition>, Box<SurfaceCondition>, Span),
    Template(SurfaceTemplate),
    Modality {
        context: Option<SurfaceTemplate>,
        threshold: Option<String>,
        body: Box<SurfaceCondition>,
        span: Span,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceTemplate {
    pub theory: String,
    pub sort: String,
    pub pieces: Vec<SurfacePiece>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfacePiece {
    Text(String),
    Local {
        name: String,
        sort: String,
    },
    Value {
        name: String,
    },
    Wildcard {
        condition: Option<Box<SurfaceCondition>>,
    },
    ContextHole,
}

pub fn written_bytes(pieces: &[SurfacePiece]) -> usize {
    pieces
        .iter()
        .map(|piece| match piece {
            SurfacePiece::Text(text) => text.len(),
            SurfacePiece::Local { name, sort } => "${:}".len() + name.len() + sort.len(),
            SurfacePiece::Value { name } => "${}".len() + name.len(),
            SurfacePiece::Wildcard { .. } => "${_}".len(),
            SurfacePiece::ContextHole => "${[]}".len(),
        })
        .sum()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundVariable {
    pub name: String,
    pub sort: String,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhereError {
    pub span: Span,
    pub message: String,
}

pub struct WhereTheory<'a> {
    pub name: &'a str,
    pub hash: [u8; 32],
    pub parser: &'a InstalledTheory,
    pub logic: &'a TheoryLogic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoweredWhere {
    pub guard: Par,
    pub written: Vec<u8>,
}

const TEMPLATE_ALLOWANCE: ReflectionAllowance = ReflectionAllowance {
    work: 1 << 20,
    bytes: 1 << 20,
};

const WILDCARD_MARK: &str = "#w";
const CONDITION_MARK: &str = "#c";
const CONTEXT_MARK: &str = "#hole";

fn ground_to_term(ground: &GroundTerm) -> Option<Term> {
    if ground.coll_type.is_some() {
        return None;
    }
    if ground.constructor == FREE_VAR_REFLECT_LABEL {
        return match ground.children.as_slice() {
            [name] if name.children.is_empty() => Some(Term::Variable(name.constructor.clone())),
            _ => None,
        };
    }
    if let Some(literal) = label_literal(&ground.constructor) {
        return ground.children.is_empty().then_some(Term::Literal(literal));
    }
    if ground.constructor.starts_with('^') {
        return None;
    }
    ground
        .children
        .iter()
        .map(ground_to_term)
        .collect::<Option<Vec<_>>>()
        .map(|children| Term::Apply(ground.constructor.clone(), children))
}

#[derive(Clone)]
pub struct TemplateToRead {
    root: CategoryId,
    sort: String,
    pieces: Vec<RuntimeTemplatePiece>,
    holes: Vec<RuntimeTemplateHole>,
    names: BTreeMap<u32, String>,
    body: usize,
}

type ReadOfTemplate = Arc<Result<TemplateReading, String>>;

impl TemplateToRead {
    pub fn key(&self, theory: &WhereTheory<'_>) -> String {
        format!(
            "{:?}\u{1f}{}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{}",
            theory.hash, self.sort, self.pieces, self.holes, self.names, self.body
        )
    }

    fn read(&self, theory: &WhereTheory<'_>) -> Result<TemplateReading, String> {
        read_template(
            theory.parser,
            &theory.logic.order,
            hole_choice(),
            (self.root, &self.sort),
            &self.pieces,
            &self.holes,
            &self.names,
            self.body,
            TEMPLATE_ALLOWANCE,
        )
    }
}

#[derive(Default)]
pub struct TemplateReadings(std::sync::Mutex<BTreeMap<String, ReadOfTemplate>>);

impl TemplateReadings {
    fn kept(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, ReadOfTemplate>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn read(&self, theory: &WhereTheory<'_>, asked: &TemplateToRead) -> ReadOfTemplate {
        let key = asked.key(theory);
        if let Some(read) = self.kept().get(&key) {
            return read.clone();
        }
        let read = Arc::new(asked.read(theory));
        self.kept().entry(key).or_insert(read).clone()
    }
}

thread_local! {
    static READINGS: std::cell::RefCell<Option<Arc<TemplateReadings>>> =
        const { std::cell::RefCell::new(None) };
    static TO_READ: std::cell::RefCell<Option<Vec<TemplateToRead>>> =
        const { std::cell::RefCell::new(None) };
}

pub fn template_readings() -> Option<Arc<TemplateReadings>> {
    READINGS.with(|cell| cell.borrow().clone())
}

pub fn with_template_readings<R>(
    readings: Option<Arc<TemplateReadings>>,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<Option<Arc<TemplateReadings>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                READINGS.with(|cell| cell.replace(previous));
            }
        }
    }
    let _restore = Restore(Some(READINGS.with(|cell| cell.replace(readings))));
    f()
}

pub fn templates_to_read(
    theory: &WhereTheory<'_>,
    matches: &SurfaceMatches,
) -> Vec<TemplateToRead> {
    struct Restore(Option<Option<Vec<TemplateToRead>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                TO_READ.with(|cell| cell.replace(previous));
            }
        }
    }
    let mut restore = Restore(Some(TO_READ.with(|cell| cell.replace(Some(Vec::new())))));
    let mut lowering = Lowering {
        theory,
        bound: &[],
        used: Vec::new(),
    };
    let _ = lowering.condition(&matches.condition, None);
    let previous = restore.0.take().unwrap_or_default();
    TO_READ
        .with(|cell| cell.replace(previous))
        .unwrap_or_default()
}

struct Lowering<'a> {
    theory: &'a WhereTheory<'a>,
    bound: &'a [BoundVariable],
    used: Vec<&'a BoundVariable>,
}

struct ReadTemplate {
    term: Term,
    conditions: Vec<Condition>,
}

impl<'a> Lowering<'a> {
    fn template(
        &mut self,
        template: &SurfaceTemplate,
        context: Option<Option<&str>>,
    ) -> Result<ReadTemplate, WhereError> {
        let refuse = |message: String| WhereError {
            span: template.span,
            message,
        };
        if template.theory != self.theory.name {
            return Err(refuse(format!(
                "the template is of theory {}, and the condition is over {}",
                template.theory, self.theory.name
            )));
        }
        let sort = |name: &str| {
            category(self.theory.parser, name)
                .ok_or_else(|| refuse(format!("{name} is not a sort of {}", self.theory.name)))
        };
        let mut pieces = Vec::new();
        let mut holes = Vec::new();
        let mut names = BTreeMap::new();
        let mut conditions = Vec::new();
        let mut context_holes = 0;
        for piece in &template.pieces {
            let (name, category) = match piece {
                SurfacePiece::Text(text) => {
                    pieces.push(RuntimeTemplatePiece::Text(text.clone()));
                    continue;
                }
                SurfacePiece::Local { name, sort: of } => {
                    if self.bound.iter().any(|bound| &bound.name == name) {
                        return Err(refuse(format!(
                            "{name} is bound by the receive; write ${{{name}}} for its value"
                        )));
                    }
                    (name.clone(), Some(sort(of)?))
                }
                SurfacePiece::Value { name } => {
                    let bound = self
                        .bound
                        .iter()
                        .find(|bound| &bound.name == name)
                        .ok_or_else(|| refuse(format!("{name} is not bound by the receive")))?;
                    if !self.used.iter().any(|used| used.name == bound.name) {
                        self.used.push(bound);
                    }
                    (name.clone(), Some(sort(&bound.sort)?))
                }
                SurfacePiece::Wildcard { .. } if context.is_some() => {
                    return Err(refuse("a context has no wildcard (R-SYN-7)".to_string()));
                }
                SurfacePiece::Wildcard { condition: None } => {
                    (format!("{WILDCARD_MARK}{}", holes.len()), None)
                }
                SurfacePiece::Wildcard {
                    condition: Some(condition),
                } => {
                    conditions.push(self.condition(condition, None)?);
                    (format!("{CONDITION_MARK}{}", conditions.len() - 1), None)
                }
                SurfacePiece::ContextHole if context.is_some() => {
                    context_holes += 1;
                    let of = match context.flatten() {
                        Some(of) => Some(sort(of)?),
                        None => None,
                    };
                    (CONTEXT_MARK.to_string(), of)
                }
                SurfacePiece::ContextHole => {
                    return Err(refuse(
                        "the mark [] is written in the context of a modality only (R-SYN-7)"
                            .to_string(),
                    ));
                }
            };
            let id = holes.len() as u32;
            pieces.push(RuntimeTemplatePiece::Hole(id));
            holes.push(RuntimeTemplateHole { id, category });
            names.insert(id, name);
        }
        if context.is_some() && context_holes != 1 {
            return Err(refuse(format!(
                "a context has exactly one [] and this one has {context_holes} (R-SYN-7)"
            )));
        }
        let root = sort(&template.sort)?;
        let asked = TemplateToRead {
            root,
            sort: template.sort.clone(),
            pieces,
            holes,
            names,
            body: written_bytes(&template.pieces),
        };
        if TO_READ.with(|cell| match cell.borrow_mut().as_mut() {
            Some(found) => {
                found.push(asked.clone());
                true
            }
            None => false,
        }) {
            return Ok(ReadTemplate {
                term: Term::Variable(String::new()),
                conditions,
            });
        }
        let reading = match template_readings() {
            Some(readings) => readings.read(self.theory, &asked),
            None => Arc::new(asked.read(self.theory)),
        };
        let reading = reading
            .as_ref()
            .as_ref()
            .map_err(|error| refuse(format!("the template does not parse: {error}")))?;
        let written = super::f1r3lang_ground::written_terms(&reading.written)
            .map_err(|error| refuse(format!("a scalar written in the template: {error}")))?;
        let term = ground_to_term(&reading.term)
            .ok_or_else(|| refuse("the template is not a first-order term".to_string()))?;
        let term = super::f1r3lang_ground::with_written(term, &written);
        Ok(ReadTemplate { term, conditions })
    }

    fn condition(
        &mut self,
        condition: &SurfaceCondition,
        at: Option<&str>,
    ) -> Result<Condition, WhereError> {
        let mut two = |left: &SurfaceCondition, right: &SurfaceCondition| {
            Ok::<_, WhereError>((
                Box::new(self.condition(left, at)?),
                Box::new(self.condition(right, at)?),
            ))
        };
        match condition {
            SurfaceCondition::True(_) => Ok(Condition::True),
            SurfaceCondition::Not(body, _) => {
                Ok(Condition::Not(Box::new(self.condition(body, at)?)))
            }
            SurfaceCondition::And(left, right, _) => {
                two(left, right).map(|(left, right)| Condition::And(left, right))
            }
            SurfaceCondition::Or(left, right, _) => {
                two(left, right).map(|(left, right)| Condition::Or(left, right))
            }
            SurfaceCondition::Implies(left, right, _) => {
                two(left, right).map(|(left, right)| Condition::Implies(left, right))
            }
            SurfaceCondition::Template(template) => {
                let read = self.template(template, None)?;
                Ok(structural(&read.term, &read.conditions))
            }
            SurfaceCondition::Modality {
                context,
                threshold,
                body,
                ..
            } => {
                let (label, reducts) = match context {
                    None => (Label::Tau, at),
                    Some(template) => {
                        let read = self.template(template, Some(at))?;
                        (
                            Label::Context(mark_hole(&read.term)),
                            Some(template.sort.as_str()),
                        )
                    }
                };
                let body = Box::new(self.condition(body, reducts)?);
                Ok(match threshold {
                    None => Condition::Diamond(label, body),
                    Some(threshold) => Condition::Graded(label, threshold.clone(), body),
                })
            }
        }
    }
}

fn mark_hole(term: &Term) -> Term {
    match term {
        Term::Variable(name) if name == CONTEXT_MARK => Term::Hole,
        Term::Apply(label, arguments) => {
            Term::Apply(label.clone(), arguments.iter().map(mark_hole).collect())
        }
        other => other.clone(),
    }
}

fn has_condition_hole(term: &Term) -> bool {
    match term {
        Term::Variable(name) => name.starts_with(CONDITION_MARK),
        Term::Apply(_, arguments) => arguments.iter().any(has_condition_hole),
        _ => false,
    }
}

fn plain_wildcards(term: &Term) -> Term {
    match term {
        Term::Variable(name) if name.starts_with(WILDCARD_MARK) => Term::Variable("_".to_string()),
        Term::Apply(label, arguments) => Term::Apply(
            label.clone(),
            arguments.iter().map(plain_wildcards).collect(),
        ),
        other => other.clone(),
    }
}

fn structural(term: &Term, conditions: &[Condition]) -> Condition {
    match term {
        Term::Variable(name) if name.starts_with(CONDITION_MARK) => name[CONDITION_MARK.len()..]
            .parse::<usize>()
            .ok()
            .and_then(|index| conditions.get(index).cloned())
            .unwrap_or(Condition::True),
        Term::Variable(name) if name.starts_with(WILDCARD_MARK) => Condition::True,
        Term::Apply(label, arguments) if has_condition_hole(term) => Condition::Construct(
            label.clone(),
            arguments
                .iter()
                .map(|argument| structural(argument, conditions))
                .collect(),
        ),
        other => Condition::Pattern(plain_wildcards(other)),
    }
}

fn syntax_reaches(item: &SyntaxItem, sorts: &mut Vec<CategoryId>, binds: &mut bool) {
    match item {
        SyntaxItem::Token(_)
        | SyntaxItem::CaptureIdent { .. }
        | SyntaxItem::CaptureToken { .. }
        | SyntaxItem::ForeignLanguage { .. }
        | SyntaxItem::Guard { .. } => {}
        SyntaxItem::Category { category, .. } => sorts.push(*category),
        SyntaxItem::Binder { category, .. } => {
            sorts.push(*category);
            *binds = true;
        }
        SyntaxItem::Collection { key, element, .. } => {
            sorts.extend(key.iter().copied());
            sorts.push(*element);
        }
        SyntaxItem::Repeat { body, .. }
        | SyntaxItem::Sequence(body)
        | SyntaxItem::Zip { body, .. }
        | SyntaxItem::Optional(body) => {
            for item in body {
                syntax_reaches(item, sorts, binds);
            }
        }
        SyntaxItem::Separated { source, .. } => syntax_reaches(source, sorts, binds),
        SyntaxItem::Mapped { source, body, .. } => {
            syntax_reaches(source, sorts, binds);
            for item in body {
                syntax_reaches(item, sorts, binds);
            }
        }
    }
}

fn values_in<'a>(template: &'a SurfaceTemplate, names: &mut Vec<&'a str>) {
    for piece in &template.pieces {
        match piece {
            SurfacePiece::Value { name } => names.push(name),
            SurfacePiece::Wildcard {
                condition: Some(condition),
            } => values_of(condition, names),
            _ => {}
        }
    }
}

fn values_of<'a>(condition: &'a SurfaceCondition, names: &mut Vec<&'a str>) {
    match condition {
        SurfaceCondition::True(_) => {}
        SurfaceCondition::Not(inner, _) => values_of(inner, names),
        SurfaceCondition::And(left, right, _)
        | SurfaceCondition::Or(left, right, _)
        | SurfaceCondition::Implies(left, right, _) => {
            values_of(left, names);
            values_of(right, names);
        }
        SurfaceCondition::Template(template) => values_in(template, names),
        SurfaceCondition::Modality { context, body, .. } => {
            if let Some(context) = context {
                values_in(context, names);
            }
            values_of(body, names);
        }
    }
}

pub fn theories_of(matches: &SurfaceMatches) -> BTreeSet<&str> {
    fn of<'a>(condition: &'a SurfaceCondition, theories: &mut BTreeSet<&'a str>) {
        match condition {
            SurfaceCondition::True(_) => {}
            SurfaceCondition::Not(inner, _) => of(inner, theories),
            SurfaceCondition::And(left, right, _)
            | SurfaceCondition::Or(left, right, _)
            | SurfaceCondition::Implies(left, right, _) => {
                of(left, theories);
                of(right, theories);
            }
            SurfaceCondition::Template(template) => {
                theories.insert(&template.theory);
            }
            SurfaceCondition::Modality { context, body, .. } => {
                if let Some(context) = context {
                    theories.insert(&context.theory);
                }
                of(body, theories);
            }
        }
    }
    let mut theories = BTreeSet::new();
    of(&matches.condition, &mut theories);
    theories
}

pub fn binder_within(grammar: &GrammarCoreV1, sort: &str) -> Option<String> {
    let start = grammar
        .categories
        .iter()
        .find(|category| category.name == sort)?
        .id;
    let mut reached = BTreeSet::from([start]);
    let mut work = vec![start];
    let mut binding: Option<&str> = None;
    let mut first = usize::MAX;
    while let Some(sort) = work.pop() {
        for (index, production) in grammar.productions.iter().enumerate() {
            if production.result != sort {
                continue;
            }
            let (mut sorts, mut binds) = (Vec::new(), false);
            for item in &production.syntax {
                syntax_reaches(item, &mut sorts, &mut binds);
            }
            if binds && index < first {
                first = index;
                binding = Some(&production.label);
            }
            for sort in sorts {
                if reached.insert(sort) {
                    work.push(sort);
                }
            }
        }
    }
    binding.map(str::to_string)
}

pub fn lower_where(
    theory: &WhereTheory<'_>,
    bound: &[BoundVariable],
    matches: &SurfaceMatches,
) -> Result<LoweredWhere, WhereError> {
    let refuse = |message: String| WhereError {
        span: matches.span,
        message,
    };
    let subject = bound
        .iter()
        .find(|variable| variable.name == matches.subject)
        .ok_or_else(|| refuse(format!("{} is not bound by the receive", matches.subject)))?;
    let undecidable = |sort: &str| {
        binder_within(theory.parser.grammar(), sort).map(|production| {
            refuse(format!(
                "terms of {sort} may hold a binder ({production}); a where-condition on them \
                 cannot be decided yet"
            ))
        })
    };
    if let Some(refusal) = undecidable(&subject.sort) {
        return Err(refusal);
    }
    let mut mentioned = Vec::new();
    values_of(&matches.condition, &mut mentioned);
    if let Some(refusal) = bound
        .iter()
        .filter(|variable| mentioned.contains(&variable.name.as_str()))
        .find_map(|variable| undecidable(&variable.sort))
    {
        return Err(refusal);
    }
    let mut lowering = Lowering {
        theory,
        bound,
        used: Vec::new(),
    };
    let condition = lowering.condition(&matches.condition, Some(&subject.sort))?;
    let named = |sort: &str| Sort::Named(sort.to_string());
    let written = Written {
        sort: named(&subject.sort),
        captures: lowering
            .used
            .iter()
            .map(|variable| TypedVariable {
                name: variable.name.clone(),
                sort: named(&variable.sort),
            })
            .collect(),
        condition,
    };
    let sorted = written
        .sorted(&theory.logic.image)
        .map_err(|error| refuse(error.to_string()))?;
    if let Some(shape) = unserved(&theory.logic.image, &sorted) {
        return Err(refuse(format!("the node does not check {shape}")));
    }
    let written = written.canonical_bytes();
    let guard = WhereGuard {
        theory: theory.hash,
        image: theory.logic.digest,
        subject: subject.index,
        captures: lowering
            .used
            .iter()
            .map(|variable| (variable.name.clone(), variable.index))
            .collect(),
        written: written.clone(),
    }
    .to_par();
    Ok(LoweredWhere { guard, written })
}
