use errors::InterpreterError;

pub mod accounting;
#[cfg(feature = "chromadb")]
pub mod chromadb_service;
#[cfg(not(feature = "chromadb"))]
#[path = "chromadb_service_stub.rs"]
pub mod chromadb_service;
pub mod compiler;
#[cfg(feature = "f1r3lang-ddl")]
pub mod collection_kind;
pub mod comparison;
pub mod contract_call;
pub mod deploy_parameters;
pub mod dispatch;
pub mod env;
pub mod errors;
#[cfg(feature = "f1r3lang-ddl")]
pub mod element_ground;
pub mod external_services;
#[cfg(feature = "f1r3lang-ddl")]
pub mod f1r3lang_ddl;
#[cfg(feature = "f1r3lang-ddl")]
pub mod f1r3lang_forks;
#[cfg(feature = "f1r3lang-ddl")]
pub mod f1r3lang_ground;
#[cfg(feature = "f1r3lang-ddl")]
pub mod f1r3lang_holes;
#[cfg(feature = "f1r3lang-ddl")]
pub mod f1r3lang_oslf;
pub mod f1r3lang_theory_store;
pub mod garbage;
pub mod guard;
pub mod host_work;
pub mod interpreter;
pub mod language;
pub mod io;
pub mod matcher;
pub mod merging;
pub mod metrics_constants;
pub mod nesting;
pub mod ollama_service;
pub mod openai_service;
pub mod operation;
pub mod pretty_printer;
pub mod reduce;
#[cfg(feature = "f1r3lang-ddl")]
pub mod scalar_kind;
pub mod registry;
pub mod rho_runtime;
pub mod rho_source;
pub mod rho_type;
pub mod storage;
pub mod substitute;
pub mod system_processes;
pub mod test_utils;
pub mod typechecker;
pub mod util;

pub fn unwrap_option_safe<A>(opt: Option<A>) -> Result<A, InterpreterError> {
    opt.ok_or_else(missing_field::<A>)
}

/// `unwrap_option_safe` for a field that is only read.
pub fn unwrap_option_ref<A>(opt: &Option<A>) -> Result<&A, InterpreterError> {
    opt.as_ref().ok_or_else(missing_field::<A>)
}

fn missing_field<A>() -> InterpreterError {
    InterpreterError::UndefinedRequiredProtobufFieldError(format!(
        "{:?}",
        std::any::type_name::<A>()
    ))
}
