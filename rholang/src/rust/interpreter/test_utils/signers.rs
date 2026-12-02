use models::rhoapi::cost_signature::Value;
use models::rhoapi::{CostSignature, Par};

use crate::rust::interpreter::accounting::delta_sigma::static_authority_signatures;
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::compiler::compiler::Compiler;
use crate::rust::interpreter::rho_runtime::RhoRuntimeImpl;

pub fn seal_signers(term: &Par) -> Vec<Sig> {
    let seals = static_authority_signatures(term).expect("a test term has canonical seals");
    let mut signers = Vec::with_capacity(seals.len());
    for seal in seals.values() {
        let mut pending: Vec<&CostSignature> = vec![seal];
        while let Some(signature) = pending.pop() {
            match &signature.value {
                Some(Value::Compound(compound)) => pending.extend(compound.elements.iter().rev()),
                Some(Value::Ground(bytes)) => {
                    let signer = Sig::Ground(bytes.clone());
                    if !signers.contains(&signer) {
                        signers.push(signer);
                    }
                }
                _ => {}
            }
        }
    }
    signers
}

pub fn cosigned_by_seals(base: &Sig, term: &Par) -> Sig {
    let signers = seal_signers(term);
    let mut atoms = Vec::with_capacity(signers.len() + 1);
    let mut pending = vec![base.clone()];
    while let Some(signature) = pending.pop() {
        match signature {
            Sig::And(left, right) => {
                pending.push(*right);
                pending.push(*left);
            }
            Sig::Unit => {}
            atom => {
                if !atoms.contains(&atom) {
                    atoms.push(atom);
                }
            }
        }
    }
    for signer in signers {
        if !atoms.contains(&signer) {
            atoms.push(signer);
        }
    }
    let mut atoms = atoms.into_iter();
    match atoms.next() {
        Some(first) => atoms.fold(first, |compound, atom| {
            Sig::And(Box::new(compound), Box::new(atom))
        }),
        None => Sig::Unit,
    }
}

pub fn cosigned_by_source_seals(base: &Sig, source: &str) -> Sig {
    match Compiler::source_to_adt(source) {
        Ok(term) => cosigned_by_seals(base, &term),
        Err(_) => base.clone(),
    }
}

pub fn sign_for_source_seals(runtime: &RhoRuntimeImpl, deployment: &Sig, source: &str) {
    let Ok(term) = Compiler::source_to_adt(source) else {
        return;
    };
    if seal_signers(&term).is_empty() {
        return;
    }
    let base = match runtime.cost.signature() {
        Sig::Unit => deployment.clone(),
        signature => signature,
    };
    runtime
        .cost
        .set_deploy_id_funded(runtime.cost.deploy_id(), cosigned_by_seals(&base, &term))
        .expect("a signed test deployment is not system authority");
}
