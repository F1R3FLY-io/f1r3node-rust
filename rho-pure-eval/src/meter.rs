use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;

#[derive(Clone, Copy, Debug)]
pub enum Work<'a> {
    Variable(&'a Par),
    And,
    Or,
    Equality { left: &'a Par, right: &'a Par },
    Comparison,
    StringComparison { left: usize, right: usize },
    Sum,
    Subtraction,
    Multiplication,
    Division,
    Modulo,
    Collection { elements: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Lt,
    Lte,
    Gt,
    Gte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ordered {
    Holds(bool),
    NotDefined,
    NotProvided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Sum,
    Subtraction,
    Multiplication,
    Division,
    Modulo,
    Concatenation,
    Difference,
    Interpolation,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Guard evaluation returns the expression by value to avoid a heap allocation per operation"
)]
pub enum Operated {
    Value(ExprInstance),
    NotDefined,
    NotProvided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matched {
    Holds(bool),
    NotDefined,
    NotProvided,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Collections {
    #[default]
    PassThrough,
    Evaluate,
}

pub trait Meter {
    fn work(&mut self, work: Work<'_>) -> Result<(), Stopped>;

    fn collections(&self) -> Collections { Collections::PassThrough }

    fn ordered(
        &mut self,
        _order: Order,
        _left: &ExprInstance,
        _right: &ExprInstance,
    ) -> Result<Ordered, Stopped> {
        Ok(Ordered::NotProvided)
    }

    fn concatenates(&mut self) -> Result<bool, Stopped> { Ok(false) }

    fn negated(&mut self, _value: &ExprInstance) -> Result<Operated, Stopped> {
        Ok(Operated::NotProvided)
    }

    fn refuses_not_a_number(&self) -> bool { false }

    fn matched(&mut self, _target: &Par, _pattern: &Par) -> Result<Matched, Stopped> {
        Ok(Matched::NotProvided)
    }

    fn operated(
        &mut self,
        _operation: Operation,
        _left: &ExprInstance,
        _right: &ExprInstance,
    ) -> Result<Operated, Stopped> {
        Ok(Operated::NotProvided)
    }
}

pub struct Evaluating;

impl Meter for Evaluating {
    fn work(&mut self, _work: Work<'_>) -> Result<(), Stopped> { Ok(()) }

    fn collections(&self) -> Collections { Collections::Evaluate }
}

pub struct Unmetered;

impl Meter for Unmetered {
    fn work(&mut self, _work: Work<'_>) -> Result<(), Stopped> { Ok(()) }
}
