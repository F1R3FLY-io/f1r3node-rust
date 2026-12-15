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

pub trait Meter {
    fn work(&mut self, work: Work<'_>) -> Result<(), Stopped>;
}

pub struct Unmetered;

impl Meter for Unmetered {
    fn work(&mut self, _work: Work<'_>) -> Result<(), Stopped> { Ok(()) }
}
