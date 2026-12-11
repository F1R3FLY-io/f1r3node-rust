// See rholang/src/main/scala/coop/rchain/rholang/interpreter/PrettyPrinter.scala

use models::rhoapi::connective::ConnectiveInstance;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    Bundle, Connective, CostSignature, EAnd, EDiv, EEq, EGt, EGte, EList, ELt, ELte, EMatches,
    EMinus, EMinusMinus, EMod, EMult, ENeg, ENeq, ENot, EOr, EPercentPercent, EPlus, EPlusPlus,
    ETuple, EVar, Expr, GUnforgeable, Match, MatchCase, New, Par, Receive, Var,
};
use models::rust::bundle_ops::BundleOps;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use prost::Message;
use shared::rust::shared::printer::Printer;
use shared::rust::shared::string_ops::wrap_with_braces;

use super::errors::InterpreterError;

#[derive(Clone)]
pub struct PrettyPrinter {
    pub free_shift: i32,
    pub bound_shift: i32,
    pub news_shift_indices: Vec<i32>,
    pub free_id: String,
    pub base_id: String,
    pub rotation: i32,
    pub max_var_count: i32,
    pub is_building_channel: bool,
}

impl PrettyPrinter {
    pub fn new() -> Self { PrettyPrinter::create(0, 0) }

    fn create(free_shift: i32, bound_shift: i32) -> Self {
        PrettyPrinter {
            free_shift,
            bound_shift,
            news_shift_indices: Vec::new(),
            free_id: String::from("free"),
            base_id: String::from("a"),
            rotation: 23,
            max_var_count: 128,
            is_building_channel: false,
        }
    }

    pub fn cap(&self, str: &str) -> String {
        match Printer::output_capped() {
            Some(n) => format!("{}...", &str[..n as usize]),

            None => str.to_string(),
        }
    }

    fn indent_string(&self) -> String { String::from("  ") }

    fn bound_id(&self) -> String { self.rotate(self.base_id.clone()) }

    fn set_base_id(&self) -> String { self.increment(self.base_id.clone()) }

    pub fn build_string_from_expr(&mut self, e: &Expr) -> String {
        // Instead of panicking on errors, return a fallback string
        // This matches Scala behavior where errors are handled gracefully
        match self._build_string_from_expr(e) {
            Ok(str) => self.cap(&str),
            Err(err) => {
                // Return a fallback message instead of panicking
                format!("<unprintable expr: {}>", err)
            }
        }
    }

    pub fn build_string_from_var(&self, v: &Var) -> String {
        self.cap(&self._build_string_from_var(v))
    }

    pub fn build_string_from_message(&mut self, m: &dyn std::any::Any) -> String {
        // Instead of panicking on unknown types, return a fallback string
        // This matches Scala behavior where errors are handled gracefully
        match self._build_string_from_message(m, 0) {
            Ok(str) => self.cap(&str),
            Err(err) => {
                // Return a fallback message instead of panicking
                // This can happen when trying to print unknown protobuf types
                format!("<unprintable: {}>", err)
            }
        }
    }

    pub fn build_channel_string(&mut self, m: &Par) -> String {
        // Instead of panicking on errors, return a fallback string
        // This matches Scala behavior where errors are handled gracefully
        match self._build_channel_string(m, 0) {
            Ok(str) => self.cap(&str),
            Err(err) => {
                // Return a fallback message instead of panicking
                format!("<unprintable channel: {}>", err)
            }
        }
    }

    fn build_string_from_unforgeable(&self, u: &GUnforgeable) -> Result<String, InterpreterError> {
        match &u.unf_instance {
            Some(instance) => match instance {
                UnfInstance::GPrivateBody(p) => {
                    Ok(format!("Unforgeable(0x{})", hex::encode(p.id.clone())))
                }
                UnfInstance::GDeployIdBody(id) => {
                    Ok(format!("DeployId(0x{})", hex::encode(id.sig.clone())))
                }
                UnfInstance::GDeployerIdBody(id) => Ok(format!(
                    "DeployerId(0x{})",
                    hex::encode(id.public_key.clone())
                )),
                UnfInstance::GSysAuthTokenBody(value) => {
                    Ok(format!("GSysAuthTokenBody({:?})", value))
                }
            },
            // TODO: Figure out if we can prevent prost from generating - OLD
            None => Ok(String::from("Nil")),
        }
    }

    fn _build_string_from_expr(&mut self, e: &Expr) -> Result<String, InterpreterError> {
        match &e.expr_instance {
            Some(instance) => match instance {
                ExprInstance::ENegBody(ENeg { p }) => Ok(format!(
                    "-{}",
                    wrap_with_braces(self.build_string_from_message(
                        p.as_ref().expect("ENeg par field was None, should be Some")
                    ))
                )),

                ExprInstance::ENotBody(ENot { p }) => Ok(format!(
                    "~{}",
                    wrap_with_braces(self.build_string_from_message(
                        p.as_ref().expect("ENot par field was None, should be Some")
                    ))
                )),

                ExprInstance::EMultBody(EMult { p1, p2 }) => Ok(format!(
                    "{} * {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EMult p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EMult p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EDivBody(EDiv { p1, p2 }) => Ok(format!(
                    "{} / {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EDiv p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EDiv p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EModBody(EMod { p1, p2 }) => Ok(format!(
                    "{} % {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EMod p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EMod p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EPercentPercentBody(EPercentPercent { p1, p2 }) => Ok(format!(
                    "{} %% {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EPercentPercent p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EPercentPercent p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EPlusBody(EPlus { p1, p2 }) => Ok(format!(
                    "{} + {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EPlus p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EPlus p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EPlusPlusBody(EPlusPlus { p1, p2 }) => Ok(format!(
                    "{} ++ {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EPlusPlus p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EPlusPlus p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EMinusBody(EMinus { p1, p2 }) => Ok(format!(
                    "{} - {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EMinus p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EMinus p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EMinusMinusBody(EMinusMinus { p1, p2 }) => Ok(format!(
                    "{} - {}",
                    self.build_string_from_message(
                        p1.as_ref()
                            .expect("EMinusMinus p1 field was None, should be Some")
                    ),
                    wrap_with_braces(
                        self.build_string_from_message(
                            p2.as_ref()
                                .expect("EMinusMinus p2 field was None, should be Some")
                        )
                    )
                )),

                ExprInstance::EAndBody(EAnd { p1, p2 }) => Ok(format!(
                    "{} && {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EAnd p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EAnd p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EOrBody(EOr { p1, p2 }) => Ok(format!(
                    "{} || {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EOr p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EOr p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EEqBody(EEq { p1, p2 }) => Ok(format!(
                    "{} == {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EEq p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EEq p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::ENeqBody(ENeq { p1, p2 }) => Ok(format!(
                    "{} != {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("ENeq p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("ENeq p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EGtBody(EGt { p1, p2 }) => Ok(format!(
                    "{} > {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EGt p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EGt p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EGteBody(EGte { p1, p2 }) => Ok(format!(
                    "{} >= {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("EGte p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("EGte p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::ELtBody(ELt { p1, p2 }) => Ok(format!(
                    "{} < {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("ELt p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("ELt p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::ELteBody(ELte { p1, p2 }) => Ok(format!(
                    "{} <= {}",
                    self.build_string_from_message(
                        p1.as_ref().expect("ELte p1 field was None, should be Some")
                    ),
                    wrap_with_braces(self.build_string_from_message(
                        p2.as_ref().expect("ELte p2 field was None, should be Some")
                    ))
                )),

                ExprInstance::EMatchesBody(EMatches { target, pattern }) => {
                    Ok(wrap_with_braces(format!(
                        "{} matches {}",
                        self.build_string_from_message(
                            target
                                .as_ref()
                                .expect("EMatches target field was None, should be Some")
                        ),
                        self.build_string_from_message(
                            pattern
                                .as_ref()
                                .expect("EMatches pattern field was None, should be Some")
                        )
                    )))
                }

                /*
                  I change this code, because list with remainder with always return comma after last element, like [x0, x1, 7,...free0]
                  However, in a conversation with Steven we decided that we should rely on Scala [x0, x1, 7...free0] (after last element we don't have comma)
                */
                // ExprInstance::EListBody(EList { ps, remainder, .. }) => Ok(format!(
                //     "[{},{}]",
                //     self.build_vec(ps),
                //     self.build_remainder_string(remainder)
                // )),
                ExprInstance::EListBody(EList { ps, remainder, .. }) => {
                    let elements = self.build_vec(ps);
                    let remainder_string = self.build_remainder_string(remainder);

                    let full_result = if remainder.is_some() && !elements.is_empty() {
                        format!("[{}{}]", elements, remainder_string)
                    } else if remainder.is_some() {
                        format!("[{}]", remainder_string)
                    } else {
                        format!("[{}]", elements)
                    };

                    Ok(full_result)
                }

                ExprInstance::ETupleBody(ETuple { ps, .. }) => {
                    Ok(format!("({})", self.build_vec(ps),))
                }

                ExprInstance::EFreeBody(free) => Ok(format!(
                    "free {}({})",
                    free.theory,
                    self.build_vec(&free.args)
                )),

                ExprInstance::EParamsBody(params) => {
                    let named = params
                        .named
                        .iter()
                        .map(|(key, value)| {
                            format!("{} = {}", key, self.build_string_from_message(value))
                        })
                        .collect::<Vec<String>>()
                        .join(", ");
                    Ok(format!(
                        "({}; {})",
                        self.build_vec(&params.positional),
                        named
                    ))
                }

                ExprInstance::ESetBody(eset) => {
                    let par_set = ParSetTypeMapper::eset_to_par_set(eset.clone());
                    let pars = par_set.ps;
                    let remainder = &par_set.remainder;

                    //TODO same problem with comma

                    // Ok(format!(
                    //     "Set({},{})",
                    //     self.build_vec(&pars.sorted_pars),
                    //     self.build_remainder_string(remainder)
                    // ))

                    let elements = self.build_vec(&pars.sorted_pars);
                    let remainder_string = self.build_remainder_string(remainder);
                    let full_result = if remainder.is_some() && !elements.is_empty() {
                        format!("Set({}{})", elements, remainder_string)
                    } else if remainder.is_some() {
                        format!("Set({})", remainder_string)
                    } else {
                        format!("Set({})", elements)
                    };

                    Ok(full_result)
                }

                ExprInstance::EMapBody(emap) => {
                    let par_map = ParMapTypeMapper::emap_to_par_map(emap.clone());
                    let sorted_list = par_map.ps.sorted_list;
                    let remainder = &par_map.remainder;
                    let mut result = String::from("{");

                    for (i, (key, value)) in sorted_list.iter().enumerate() {
                        result.push_str(&self.build_string_from_message(key));
                        result.push_str(" : ");
                        result.push_str(&self.build_string_from_message(value));

                        if i != sorted_list.len() - 1 {
                            result.push_str(", ");
                        }
                    }

                    result.push_str(&self.build_remainder_string(remainder));
                    result.push('}');

                    Ok(result)
                }

                ExprInstance::EPathmapBody(pathmap) => {
                    // Similar to EListBody - print elements in pathmap syntax {| ... |}
                    let elements = self.build_vec(&pathmap.ps);
                    let remainder_string = self.build_remainder_string(&pathmap.remainder);

                    let full_result = if pathmap.remainder.is_some() && !elements.is_empty() {
                        format!("{{|{}{}|}}", elements, remainder_string)
                    } else if pathmap.remainder.is_some() {
                        format!("{{|{}|}}", remainder_string)
                    } else {
                        format!("{{|{}|}}", elements)
                    };

                    Ok(full_result)
                }

                ExprInstance::EZipperBody(zipper) => {
                    // Print zipper showing the underlying PathMap and current position
                    let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                    let elements = self.build_vec(&pathmap.ps);
                    let remainder_string = self.build_remainder_string(&pathmap.remainder);
                    let zipper_type = if zipper.is_write_zipper {
                        "WriteZipper"
                    } else {
                        "ReadZipper"
                    };

                    let pathmap_repr = if pathmap.remainder.is_some() && !elements.is_empty() {
                        format!("{{|{}{}|}}", elements, remainder_string)
                    } else if pathmap.remainder.is_some() {
                        format!("{{|{}|}}", remainder_string)
                    } else {
                        format!("{{|{}|}}", elements)
                    };

                    // Format current_path as a readable list
                    let current_path_repr = if zipper.current_path.is_empty() {
                        "[]".to_string()
                    } else {
                        use models::rust::path_map_encoder::SExpr;

                        let path_segments: Vec<String> = zipper
                            .current_path
                            .iter()
                            .map(|segment| {
                                // Decode S-expression to get readable format
                                SExpr::decode(segment)
                                    .ok()
                                    .map(|sexpr| {
                                        // For simple symbols, the string may already have quotes
                                        // (e.g., from Rholang strings like "books")
                                        match sexpr {
                                            SExpr::Symbol(s) => {
                                                // If it's already quoted, use as-is; otherwise add quotes
                                                if s.starts_with('"') && s.ends_with('"') {
                                                    s
                                                } else {
                                                    format!("\"{}\"", s)
                                                }
                                            }
                                            SExpr::List(_) => sexpr.to_string(),
                                        }
                                    })
                                    .unwrap_or_else(|| format!("0x{}", hex::encode(segment)))
                            })
                            .collect();
                        format!("[{}]", path_segments.join(", "))
                    };

                    // Format: ReadZipper(at: ["books", "fiction"], {| ... |})
                    Ok(format!(
                        "{}(at: {}, {})",
                        zipper_type, current_path_repr, pathmap_repr
                    ))
                }

                ExprInstance::EVarBody(EVar { v }) => Ok(self.build_string_from_var(
                    v.as_ref()
                        .expect("var field on EVar was None, should be Some"),
                )),

                ExprInstance::GBool(b) => Ok(b.to_string()),
                ExprInstance::GInt(i) => Ok(i.to_string()),
                ExprInstance::GUint64(u) => Ok(format!("{}u64", u)),
                ExprInstance::GInt32(u) => Ok(format!("{}i32", u)),
                ExprInstance::GUint32(u) => Ok(format!("{}u32", u)),
                ExprInstance::GUint16(u) => Ok(format!("{}u16", u)),
                ExprInstance::GUint8(u) => Ok(format!("{}u8", u)),
                ExprInstance::GString(s) => Ok(format!("\"{}\"", s)),
                ExprInstance::GUri(u) => Ok(format!("`{}`", u)),
                ExprInstance::EMethodBody(method) => {
                    let args: Vec<String> = method
                        .arguments
                        .iter()
                        .map(|arg| self.build_string_from_message(arg))
                        .collect();

                    let args_string = args.join(", ");

                    Ok(format!(
                        "({}).{}({})",
                        self.build_string_from_message(
                            method
                                .target
                                .as_ref()
                                .expect("target field on Method was None, should be Some")
                        ),
                        method.method_name,
                        args_string
                    ))
                }
                ExprInstance::GByteArray(bs) => Ok(hex::encode(bs)),
                ExprInstance::GDouble(bits) => {
                    let f = f64::from_bits(*bits);
                    if f == f.floor() && f.is_finite() {
                        Ok(format!("{:.1}f64", f))
                    } else {
                        Ok(format!("{}f64", f))
                    }
                }
                ExprInstance::GFloat32(bits) => {
                    let f = f32::from_bits(*bits);
                    if f == f.floor() && f.is_finite() {
                        Ok(format!("{:.1}f32", f))
                    } else {
                        Ok(format!("{}f32", f))
                    }
                }
                ExprInstance::GBigInt(bytes) => {
                    Ok(format!("{}n", twos_complement_to_decimal(bytes)))
                }
                ExprInstance::GBigRat(rat) => {
                    let num_str = twos_complement_to_decimal(&rat.numerator);
                    let den_str = twos_complement_to_decimal(&rat.denominator);
                    Ok(format!("{}/{}r", num_str, den_str))
                }
                ExprInstance::GFixedPoint(fp) => {
                    let unscaled_str = twos_complement_to_decimal(&fp.unscaled);
                    if fp.scale == 0 {
                        Ok(format!("{}p0", unscaled_str))
                    } else {
                        let scale = fp.scale as usize;
                        let is_negative = unscaled_str.starts_with('-');
                        let digits = if is_negative {
                            &unscaled_str[1..]
                        } else {
                            &unscaled_str
                        };
                        if digits.len() <= scale {
                            let padded = format!("{:0>width$}", digits, width = scale + 1);
                            let (integer, fraction) = padded.split_at(padded.len() - scale);
                            let prefix = if is_negative { "-" } else { "" };
                            Ok(format!("{}{}.{}p{}", prefix, integer, fraction, scale))
                        } else {
                            let (integer, fraction) = digits.split_at(digits.len() - scale);
                            let prefix = if is_negative { "-" } else { "" };
                            Ok(format!("{}{}.{}p{}", prefix, integer, fraction, scale))
                        }
                    }
                }
                ExprInstance::ELambdaBody(lambda) => {
                    let params = (0..lambda.bind_count)
                        .map(|i| format!("_{}", i))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let body = self.build_string_from_message(
                        lambda
                            .body
                            .as_ref()
                            .expect("ELambda body field was None, should be Some"),
                    );
                    Ok(format!("(({}) => {})", params, wrap_with_braces(body)))
                }
                ExprInstance::EAppBody(app) => {
                    let fun = self.build_string_from_message(
                        app.fun
                            .as_ref()
                            .expect("EApp fun field was None, should be Some"),
                    );
                    let args = app
                        .args
                        .iter()
                        .map(|a| self.build_string_from_message(a))
                        .collect::<Vec<_>>()
                        .join(", ");
                    Ok(format!("{}({})", fun, args))
                }
                ExprInstance::EPiBody(pi) => {
                    let codomain = self.build_string_from_message(
                        pi.codomain
                            .as_ref()
                            .expect("EPi codomain field was None, should be Some"),
                    );
                    // Non-dependent sugar: 1-param Pi with codomain never
                    // referencing the binder. Phase 2a stores both forms
                    // identically, so render always with explicit params.
                    let params = pi
                        .param_types
                        .iter()
                        .enumerate()
                        .map(|(i, p)| format!("_{}: {}", i, self.build_string_from_message(p)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    Ok(format!("(({}) -> {})", params, wrap_with_braces(codomain)))
                }
            },
            // TODO: Figure out if we can prevent prost from generating - OLD
            None => Ok(String::from("Nil")),
        }
    }

    /*
      I change this code, because we should properly work with option remainder, based on "list_should_print" test,
      without a detailed treatment of each case, we will have the following result:
      "[x0, x1, 7...Var { var_instance: Some(FreeVar(0)) }]" instead of "[x0, x1, 7...free0]"

      So,  format!("...{:?}", v) not enough for all cases.
    */
    fn build_remainder_string(&self, remainder: &Option<Var>) -> String {
        // match remainder {
        //     Some(v) => {
        //         format!("...{:?}", v)
        //     }
        //     None => format!(""),
        // }

        match remainder {
            Some(v) => match &v.var_instance {
                Some(VarInstance::FreeVar(level)) => {
                    format!("...free{}", self.free_shift + level)
                }
                Some(VarInstance::BoundVar(level)) => {
                    format!("...bound{}", self.bound_shift + level)
                }
                Some(VarInstance::Wildcard(_)) => String::from("..._"),
                None => String::from("...Nil"),
            },
            None => String::new(),
        }
    }

    fn _build_string_from_var(&self, v: &Var) -> String {
        match &v.var_instance {
            Some(instance) => match instance {
                VarInstance::FreeVar(level) => {
                    format!("{}{}", self.free_id, self.free_shift + level)
                }
                VarInstance::BoundVar(level) => {
                    let prefix = if PrettyPrinter::is_new_var(
                        level,
                        self.news_shift_indices.clone(),
                        self.bound_shift,
                    ) && !self.is_building_channel
                    {
                        "*".to_string()
                    } else {
                        "".to_string()
                    };

                    format!(
                        "{}{}",
                        prefix,
                        self.bound_id() + &(self.bound_shift - level - 1).to_string()
                    )
                }
                VarInstance::Wildcard(_) => String::from("_"),
            },
            None => String::from("@Nil"),
        }
    }

    fn _build_channel_string(
        &mut self,
        p: &Par,
        indent: usize,
    ) -> Result<String, InterpreterError> {
        let quote_if_not_new = |s: String, news_shift_indices: Vec<i32>, bound_shift: i32| {
            let is_bound_new = match p.exprs.as_slice() {
                [x] => match &x.expr_instance {
                    Some(instance) => match instance {
                        ExprInstance::EVarBody(EVar { v }) => match v {
                            Some(v) => match &v.var_instance {
                                Some(instance) => match instance {
                                    VarInstance::BoundVar(level) => PrettyPrinter::is_new_var(
                                        level,
                                        news_shift_indices,
                                        bound_shift,
                                    ),
                                    _ => false,
                                },
                                None => false,
                            },
                            None => false,
                        },

                        _ => false,
                    },
                    None => false,
                },
                _ => false,
            };

            if is_bound_new {
                s
            } else {
                format!("@{{{}}}", s)
            }
        };

        self.is_building_channel = true;
        let str = self._build_string_from_message(p, indent)?;
        if str.len() > 60 {
            Ok(quote_if_not_new(
                str,
                self.news_shift_indices.clone(),
                self.bound_shift,
            ))
        } else {
            let whitespace = "\n(\\s\\s)*";
            let replaced = regex::Regex::new(whitespace)
                .unwrap()
                .replace_all(&str, " ");
            Ok(quote_if_not_new(
                replaced.to_string(),
                self.news_shift_indices.clone(),
                self.bound_shift,
            ))
        }
    }

    fn _build_string_from_message(
        &mut self,
        m: &dyn std::any::Any,
        indent: usize,
    ) -> Result<String, InterpreterError> {
        if let Some(v) = m.downcast_ref::<Var>() {
            Ok(self.build_string_from_var(v))
        } else if let Some(s) = m.downcast_ref::<models::rhoapi::Send>() {
            let str = if s.persistent {
                String::from("!!(")
            } else {
                String::from("!(")
            };

            let data_str = s
                .data
                .iter()
                .map(|p| self.build_string_from_message(p))
                .collect::<Vec<String>>()
                .join(", ");

            Ok(format!(
                "{}{}{})",
                self.build_string_from_message(
                    s.chan
                        .as_ref()
                        .expect("channel field on Send was None, should be Some")
                ),
                str,
                data_str
            ))
        } else if let Some(r) = m.downcast_ref::<Receive>() {
            let (totally_free, binds_string) = r.binds.iter().enumerate().try_fold(
                (0, String::from("")),
                |(previous_free, mut string), (i, bind)| {
                    self.free_shift = self.bound_shift + previous_free;
                    self.bound_shift = 0;
                    self.free_id = self.bound_id();
                    self.base_id = self.set_base_id();

                    let bind_string = self.build_pattern(&bind.patterns);
                    if bind.cost_signature.is_some() {
                        string.push_str("{% ");
                    }
                    string.push_str(&bind_string);

                    if r.persistent {
                        string.push_str(" <= ");
                    } else if r.peek {
                        string.push_str(" <<- ");
                    } else {
                        string.push_str(" <- ");
                    }

                    string.push_str(
                        &self._build_channel_string(
                            bind.source
                                .as_ref()
                                .expect("source field on bind was None, should be Some"),
                            indent,
                        )?,
                    );

                    if let Some(signature) = &bind.cost_signature {
                        string.push_str(" %}[");
                        string.push_str(&self.build_cost_signature(Some(signature), indent)?);
                        string.push(']');
                    }

                    if i != r.binds.len() - 1 {
                        string.push_str("  & ");
                    }

                    Ok::<(i32, std::string::String), InterpreterError>((
                        bind.free_count + previous_free,
                        string,
                    ))
                },
            )?;

            self.bound_shift += totally_free;
            let body_str = self.build_string_from_message(
                r.body
                    .as_ref()
                    .expect("body field on receive was None, should be Some"),
            );

            if !body_str.is_empty() {
                Ok(format!(
                    "for( {} ) {{\n{}{}{}\n{}}}",
                    binds_string,
                    self.indent_string().repeat(indent + 1),
                    body_str,
                    self.indent_string().repeat(indent),
                    ""
                ))
            } else {
                Ok(format!("for( {} ) {{}}", binds_string))
            }
        } else if let Some(b) = m.downcast_ref::<Bundle>() {
            Ok(format!(
                "{}{{\n{}{}\n}}",
                BundleOps::show(b),
                self.indent_string().repeat(indent + 1),
                self._build_string_from_message(
                    b.body
                        .as_ref()
                        .expect("body field on bundle was None, should be Some"),
                    indent + 1
                )?
            ))
        } else if let Some(n) = m.downcast_ref::<New>() {
            let introduced_news_shift_idx: Vec<i32> =
                (0..n.bind_count).map(|i| i + self.bound_shift).collect();

            let result = format!(
                "new {} in {{\n{}{}",
                self.build_variables(n.bind_count),
                self.indent_string().repeat(indent + 1),
                {
                    self.bound_shift += n.bind_count;
                    self.news_shift_indices = self
                        .news_shift_indices
                        .clone()
                        .into_iter()
                        .chain(introduced_news_shift_idx)
                        .collect();
                    self._build_string_from_message(
                        n.p.as_ref()
                            .expect("p field on New was None, should be Some"),
                        indent + 1,
                    )?
                }
            );

            Ok(format!(
                "{}\n{}{}",
                result,
                self.indent_string().repeat(indent),
                "}"
            ))
        } else if let Some(e) = m.downcast_ref::<Expr>() {
            Ok(self.build_string_from_expr(e))
        } else if let Some(m) = m.downcast_ref::<Match>() {
            let result = format!(
                "match {} {{\n{}{}",
                self.build_string_from_message(&m.target),
                self.indent_string().repeat(indent + 1),
                m.cases.iter().enumerate().fold(
                    Ok(String::new()),
                    |acc: Result<String, InterpreterError>, (i, match_case)| {
                        let string = acc?;

                        let case_string = format!(
                            "{}{}{}",
                            self.indent_string().repeat(indent + 1),
                            self.build_match_case(match_case, indent + 1)?,
                            if i != m.cases.len() - 1 { "\n" } else { "" }
                        );

                        Ok(string + &case_string)
                    }
                )?
            );

            Ok(format!(
                "{}\n{}{}",
                result,
                self.indent_string().repeat(indent),
                "}"
            ))
        } else if let Some(u) = m.downcast_ref::<GUnforgeable>() {
            self.build_string_from_unforgeable(u)
        } else if let Some(c) = m.downcast_ref::<Connective>() {
            match &c.connective_instance {
                Some(conn_instance) => match conn_instance {
                    ConnectiveInstance::ConnAndBody(value) => Ok(format!(
                        "{{ {} }}",
                        value
                            .ps
                            .iter()
                            .map(|p| self.build_string_from_message(p))
                            .collect::<Vec<String>>()
                            .join(" /\\ ")
                    )),
                    ConnectiveInstance::ConnOrBody(value) => Ok(format!(
                        "{{ {} }}",
                        value
                            .ps
                            .iter()
                            .map(|p| self.build_string_from_message(p))
                            .collect::<Vec<String>>()
                            .join(" \\/ ")
                    )),
                    ConnectiveInstance::ConnNotBody(value) => {
                        Ok(format!("~{{{}}}", self.build_string_from_message(value)))
                    }
                    ConnectiveInstance::VarRefBody(value) => Ok(format!(
                        "={}{}",
                        self.free_id,
                        self.free_shift - value.index - 1
                    )),
                    ConnectiveInstance::ConnBool(_) => Ok(String::from("Bool")),
                    ConnectiveInstance::ConnInt(_) => Ok(String::from("Int")),
                    ConnectiveInstance::ConnString(_) => Ok(String::from("String")),
                    ConnectiveInstance::ConnUri(_) => Ok(String::from("Uri")),
                    ConnectiveInstance::ConnByteArray(_) => Ok(String::from("ByteArray")),
                    ConnectiveInstance::ConnType(_) => Ok(String::from("Type")),
                    ConnectiveInstance::ConnInt32(_) => Ok(String::from("Int32")),
                    ConnectiveInstance::ConnUint64(_) => Ok(String::from("UInt64")),
                    ConnectiveInstance::ConnUint32(_) => Ok(String::from("UInt32")),
                    ConnectiveInstance::ConnUint16(_) => Ok(String::from("UInt16")),
                    ConnectiveInstance::ConnUint8(_) => Ok(String::from("UInt8")),
                    ConnectiveInstance::ConnFloat64(_) => Ok(String::from("Float64")),
                    ConnectiveInstance::ConnFloat32(_) => Ok(String::from("Float32")),
                    ConnectiveInstance::ConnBigInt(_) => Ok(String::from("BigInt")),
                    ConnectiveInstance::ConnBigRat(_) => Ok(String::from("BigRat")),
                    ConnectiveInstance::ConnFixedPointBody(body) => {
                        let default_par = Par::default();
                        let scale = body.scale.as_ref().unwrap_or(&default_par);
                        Ok(format!(
                            "FixedPoint({})",
                            self.build_string_from_message(scale)
                        ))
                    }
                },
                None => Ok(String::new()),
            }
        } else if let Some(block) = m.downcast_ref::<models::rhoapi::UseBlock>() {
            let space = self._build_channel_string(
                block
                    .space
                    .as_ref()
                    .expect("space field on UseBlock was None, should be Some"),
                indent,
            )?;
            let body = self._build_string_from_message(
                block
                    .body
                    .as_ref()
                    .expect("body field on UseBlock was None, should be Some"),
                indent + 1,
            )?;
            Ok(format!(
                "use {} {{\n{}{}\n{}}}",
                space,
                self.indent_string().repeat(indent + 1),
                body,
                self.indent_string().repeat(indent)
            ))
        } else if let Some(p) = m.downcast_ref::<Par>() {
            if self.is_empty_par(p) {
                Ok(String::from("Nil"))
            } else {
                // Iterate through Par fields directly (like Scala does) instead of boxing and downcasting
                // This avoids type erasure issues that cause panics when downcast_ref fails
                let mut prev_non_empty = false;
                let mut result = String::new();

                // Process bundles
                if !p.bundles.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, bundle) in p.bundles.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(bundle, indent)?);
                        if index != p.bundles.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process sends
                if !p.sends.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, send) in p.sends.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(send, indent)?);
                        if index != p.sends.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process receives
                if !p.receives.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, receive) in p.receives.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(receive, indent)?);
                        if index != p.receives.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process news
                if !p.news.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, new_item) in p.news.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(new_item, indent)?);
                        if index != p.news.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process exprs
                if !p.exprs.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, expr) in p.exprs.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(expr, indent)?);
                        if index != p.exprs.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process matches
                if !p.matches.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, match_item) in p.matches.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(match_item, indent)?);
                        if index != p.matches.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process unforgeables
                if !p.unforgeables.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, unforgeable) in p.unforgeables.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(unforgeable, indent)?);
                        if index != p.unforgeables.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                // Process connectives
                if !p.connectives.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, connective) in p.connectives.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(connective, indent)?);
                        if index != p.connectives.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                    prev_non_empty = true;
                }

                for term in &p.cost_signed_terms {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    let body = self._build_string_from_message(
                        term.body.as_ref().ok_or_else(|| {
                            InterpreterError::BugFoundError(
                                "signed term without a body".to_string(),
                            )
                        })?,
                        indent,
                    )?;
                    let signature = self.build_cost_signature(term.signature.as_ref(), indent)?;
                    result.push_str(&format!("{{% {} %}}[{}]", body, signature));
                    prev_non_empty = true;
                }

                for stack in &p.cost_stacks {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for cell in &stack.cells {
                        result.push_str(&self.build_cost_signature(Some(cell), indent)?);
                        result.push_str(" :: ");
                    }
                    result.push_str("()");
                    prev_non_empty = true;
                }

                if !p.use_blocks.is_empty() {
                    if prev_non_empty {
                        result.push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                    }
                    for (index, block) in p.use_blocks.iter().enumerate() {
                        result.push_str(&self._build_string_from_message(block, indent)?);
                        if index != p.use_blocks.len() - 1 {
                            result
                                .push_str(&format!(" |\n{}", self.indent_string().repeat(indent)));
                        }
                    }
                }

                Ok(result)
            }
        } else {
            Err(InterpreterError::BugFoundError(format!(
                "Attempt to print unknown prost::Message type: {:?}",
                m
            )))
        }
    }

    fn increment(&self, id: String) -> String {
        fn inc_char(char_id: char) -> char { ((char_id as u8 + 1 - b'a') % 26 + b'a') as char }

        let new_id = inc_char(id.chars().last().unwrap());

        if new_id == 'a' {
            if id.len() > 1 {
                self.increment(id[..id.len() - 1].to_string()) + new_id.to_string().as_str()
            } else {
                "aa".to_string()
            }
        } else {
            id[..id.len() - 1].to_string() + new_id.to_string().as_str()
        }
    }

    fn rotate(&self, id: String) -> String {
        id.chars()
            .map(|char| ((char as u8 + self.rotation as u8 - b'a') % 26 + b'a') as char)
            .collect()
    }

    fn build_variables(&self, bind_count: i32) -> String {
        (0..std::cmp::min(self.max_var_count, bind_count))
            .map(|i| format!("{}{}", self.bound_id(), self.bound_shift + i))
            .collect::<Vec<String>>()
            .join(", ")
    }

    fn build_vec(&mut self, s: &Vec<Par>) -> String {
        s.iter().enumerate().fold(String::new(), |string, (i, p)| {
            let mut result = string;

            result.push_str(&self.build_string_from_message(p));

            if i != s.len() - 1 {
                result.push_str(", ");
            }

            result
        })
    }

    fn build_pattern(&mut self, patterns: &Vec<Par>) -> String {
        patterns
            .iter()
            .enumerate()
            .fold(String::new(), |string, (i, pattern)| {
                let mut result = string;

                result.push_str(&self.build_channel_string(pattern));

                if i != patterns.len() - 1 {
                    result.push_str(", ");
                }

                result
            })
    }

    fn build_match_case(
        &mut self,
        match_case: &MatchCase,
        indent: usize,
    ) -> Result<String, InterpreterError> {
        let pattern_free = match_case.free_count;
        let open_brace = format!("{{\n{}", self.indent_string().repeat(indent + 1));
        let close_brace = format!("\n{}}}", self.indent_string().repeat(indent));

        self.free_shift = self.bound_shift;
        self.bound_shift = 0;
        self.free_id = self.bound_id();
        self.base_id = self.set_base_id();

        Ok(format!(
            "{} => {}{}{}",
            self._build_string_from_message(
                match_case
                    .pattern
                    .as_ref()
                    .expect("pattern field on MatchCase was None, should be Some"),
                indent
            )?,
            open_brace,
            {
                self.bound_shift += pattern_free;
                self._build_string_from_message(
                    match_case
                        .source
                        .as_ref()
                        .expect("source field on MatchCase was None, should be Some"),
                    indent + 1,
                )?
            },
            close_brace
        ))
    }

    fn is_empty_par(&self, p: &Par) -> bool {
        p.sends.is_empty()
            && p.receives.is_empty()
            && p.news.is_empty()
            && p.exprs.is_empty()
            && p.matches.is_empty()
            && p.unforgeables.is_empty()
            && p.bundles.is_empty()
            && p.connectives.is_empty()
            && p.cost_signed_terms.is_empty()
            && p.cost_stacks.is_empty()
            && p.use_blocks.is_empty()
    }

    fn build_cost_signature(
        &mut self,
        signature: Option<&CostSignature>,
        indent: usize,
    ) -> Result<String, InterpreterError> {
        match signature.and_then(|signature| signature.value.as_ref()) {
            None => Err(InterpreterError::BugFoundError(
                "cost signature without a value".to_string(),
            )),
            Some(CostSignatureValue::Unit(_)) => Ok("()".to_string()),
            Some(CostSignatureValue::Signer(index)) => Ok(format!("signer {index}")),
            Some(CostSignatureValue::Ground(bytes)) => Ok(ground_signature_name(bytes)),
            Some(CostSignatureValue::BoundLevel(level)) => Ok(self._build_string_from_var(&Var {
                var_instance: Some(VarInstance::BoundVar(*level)),
            })),
            Some(CostSignatureValue::Quote(par)) => Ok(format!(
                "# {{ {} }}",
                self._build_string_from_message(par, indent)?
            )),
            Some(CostSignatureValue::Name(par)) => Ok(format!(
                "@{{ {} }}",
                self._build_string_from_message(par, indent)?
            )),
            Some(CostSignatureValue::Compound(compound)) => Ok(compound
                .elements
                .iter()
                .map(|element| self.build_cost_signature(Some(element), indent))
                .collect::<Result<Vec<_>, _>>()?
                .join(" (*) ")),
        }
    }

    fn is_new_var(level: &i32, news_shift_indices: Vec<i32>, bound_shift: i32) -> bool {
        news_shift_indices.contains(&(bound_shift - level - 1))
    }
}

fn ground_signature_name(bytes: &[u8]) -> String {
    let decoded = Par::decode(bytes)
        .ok()
        .and_then(|par| match par.exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::GString(name)),
            }] => Some(name.clone()),
            _ => None,
        });
    decoded.unwrap_or_else(|| format!("0x{}", hex::encode(bytes)))
}

fn twos_complement_to_decimal(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "0".to_string();
    }
    num_bigint::BigInt::from_signed_bytes_be(bytes).to_string()
}

// rholang/src/test/scala/coop/rchain/rholang/interpreter/PrettyPrinterTest.scala
#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use rholang_parser::ast::Proc;

    use crate::rust::interpreter::compiler::normalize::{normalize_ann_proc, ProcVisitOutputs};
    use crate::rust::interpreter::compiler::normalizer::ground_normalize_matcher::normalize_ground;
    use crate::rust::interpreter::errors::InterpreterError;
    use crate::rust::interpreter::pretty_printer::PrettyPrinter;
    use crate::rust::interpreter::test_utils::utils::collection_proc_visit_inputs_and_env;

    //ground tests
    #[test]
    fn bool_true_should_print_as_true() {
        let proc = Proc::BoolLiteral(true);
        let expr = normalize_ground(&proc).unwrap();
        let mut printer = PrettyPrinter::new();

        assert_eq!(printer.build_string_from_expr(&expr), "true");
    }

    #[test]
    fn bool_false_should_print_as_false() {
        let proc = Proc::BoolLiteral(false);
        let expr = normalize_ground(&proc).unwrap();
        let mut printer = PrettyPrinter::new();

        assert_eq!(printer.build_string_from_expr(&expr), "false");
    }

    #[test]
    fn ground_int_should_print_as_string_int() {
        let proc = Proc::LongLiteral(7);
        let expr = normalize_ground(&proc).unwrap();
        let mut printer = PrettyPrinter::new();

        assert_eq!(printer.build_string_from_expr(&expr), "7".to_string());
    }

    #[test]
    fn ground_string_should_print_as_string() {
        let proc = Proc::StringLiteral("String");
        let expr = normalize_ground(&proc).unwrap();
        let target: String = "\"String\"".to_string();
        let mut printer = PrettyPrinter::new();

        assert_eq!(printer.build_string_from_expr(&expr), target);
    }

    #[test]
    fn prime_check_strings_should_print_correctly() {
        let mut printer = PrettyPrinter::new();

        let nil_proc = Proc::StringLiteral("Nil");
        let nil_expr = normalize_ground(&nil_proc).unwrap();
        assert_eq!(printer.build_string_from_expr(&nil_expr), "\"Nil\"");

        let pr_proc = Proc::StringLiteral("Pr");
        let pr_expr = normalize_ground(&pr_proc).unwrap();
        assert_eq!(printer.build_string_from_expr(&pr_expr), "\"Pr\"");

        let co_proc = Proc::StringLiteral("Co");
        let co_expr = normalize_ground(&co_proc).unwrap();
        assert_eq!(printer.build_string_from_expr(&co_expr), "\"Co\"");
    }

    #[test]
    fn ground_uri_should_print_with_back_ticks() {
        let proc = Proc::UriLiteral("Uri".into());
        let expr = normalize_ground(&proc).unwrap();
        let target: String = "`Uri`".to_string();
        let mut printer = PrettyPrinter::new();

        assert_eq!(printer.build_string_from_expr(&expr), target);
    }

    //collections tests
    #[test]
    fn list_should_print() {
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (inputs, env) = collection_proc_visit_inputs_and_env();
        let parser = rholang_parser::RholangParser::new();

        // Create list: [P, *x, 7...ignored]
        let proc = ParBuilderUtil::create_ast_list(
            vec![
                ParBuilderUtil::create_ast_proc_var("P", &parser),
                ParBuilderUtil::create_ast_eval_name_var("x", &parser),
                ParBuilderUtil::create_ast_long_literal(7, &parser),
            ],
            Some(ParBuilderUtil::create_ast_var("ignored")),
            &parser,
        );

        let mut printer = PrettyPrinter::create(0, 2);
        let normalizer_result: Result<ProcVisitOutputs, InterpreterError> =
            normalize_ann_proc(&proc, inputs.clone(), &env, &parser);
        let normalizer_result_as_par = &normalizer_result.unwrap().par;
        let result = printer.build_string_from_message(normalizer_result_as_par);

        assert_eq!(result, "[x0, x1, 7...free0]");
    }

    #[test]
    fn set_should_print() {
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (inputs, env) = collection_proc_visit_inputs_and_env();
        let parser = rholang_parser::RholangParser::new();

        // Create set: Set(P, *x, 7...ignored)
        let proc = ParBuilderUtil::create_ast_set(
            vec![
                ParBuilderUtil::create_ast_proc_var("P", &parser),
                ParBuilderUtil::create_ast_eval_name_var("x", &parser),
                ParBuilderUtil::create_ast_long_literal(7, &parser),
            ],
            Some(ParBuilderUtil::create_ast_var("ignored")),
            &parser,
        );

        let mut printer = PrettyPrinter::create(0, 2);
        let normalizer_result: Result<ProcVisitOutputs, InterpreterError> =
            normalize_ann_proc(&proc, inputs.clone(), &env, &parser);
        let normalizer_result_as_par = &normalizer_result.unwrap().par;
        let result = printer.build_string_from_message(normalizer_result_as_par);

        assert_eq!(result, "Set(7, x1, x0...free0)");
    }

    #[test]
    fn map_should_print() {
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (inputs, env) = collection_proc_visit_inputs_and_env();
        let parser = rholang_parser::RholangParser::new();

        // Create map: {7 : "Seven", P : *x...ignored}
        let proc = ParBuilderUtil::create_ast_map(
            vec![
                ParBuilderUtil::create_ast_key_value_pair(
                    ParBuilderUtil::create_ast_long_literal(7, &parser),
                    ParBuilderUtil::create_ast_string_literal("Seven", &parser),
                ),
                ParBuilderUtil::create_ast_key_value_pair(
                    ParBuilderUtil::create_ast_proc_var("P", &parser),
                    ParBuilderUtil::create_ast_eval_name_var("x", &parser),
                ),
            ],
            Some(ParBuilderUtil::create_ast_var("ignored")),
            &parser,
        );

        let mut printer = PrettyPrinter::create(0, 2);
        let normalizer_result: Result<ProcVisitOutputs, InterpreterError> =
            normalize_ann_proc(&proc, inputs.clone(), &env, &parser);
        let normalizer_result_as_par = &normalizer_result.unwrap().par;
        let result = printer.build_string_from_message(normalizer_result_as_par);

        assert_eq!(result, "{7 : \"Seven\", x0 : x1...free0}");
    }

    #[test]
    fn map_should_print_commas_correctly() {
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (inputs, env) = collection_proc_visit_inputs_and_env();
        let parser = rholang_parser::RholangParser::new();

        // Create map: {"c" : 3, "b" : 2, "a" : 1}
        let proc = ParBuilderUtil::create_ast_map(
            vec![
                ParBuilderUtil::create_ast_key_value_pair(
                    ParBuilderUtil::create_ast_string_literal("c", &parser),
                    ParBuilderUtil::create_ast_long_literal(3, &parser),
                ),
                ParBuilderUtil::create_ast_key_value_pair(
                    ParBuilderUtil::create_ast_string_literal("b", &parser),
                    ParBuilderUtil::create_ast_long_literal(2, &parser),
                ),
                ParBuilderUtil::create_ast_key_value_pair(
                    ParBuilderUtil::create_ast_string_literal("a", &parser),
                    ParBuilderUtil::create_ast_long_literal(1, &parser),
                ),
            ],
            None,
            &parser,
        );

        let mut printer = PrettyPrinter::new();
        let normalizer_result: Result<ProcVisitOutputs, InterpreterError> =
            normalize_ann_proc(&proc, inputs.clone(), &env, &parser);
        let normalizer_result_as_par = &normalizer_result.unwrap().par;
        let result = printer.build_string_from_message(normalizer_result_as_par);

        let target = r#"{"a" : 1, "b" : 2, "c" : 3}"#;
        assert_eq!(result, target);
    }

    mod direct_ast {
        use models::rhoapi::connective::ConnectiveInstance;
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::g_unforgeable::UnfInstance;
        use models::rhoapi::var::VarInstance;
        use models::rhoapi::{
            Bundle, Connective, ConnectiveBody, EAnd, EDiv, EEq, EGt, EGte, EList, ELt, ELte,
            EMatches, EMethod, EMinus, EMinusMinus, EMod, EMult, ENeg, ENeq, ENot, EOr, EPathMap,
            EPercentPercent, EPlus, EPlusPlus, ETuple, EVar, EZipper, Expr, GBigRational,
            GDeployId, GDeployerId, GFixedPoint, GPrivate, GSysAuthToken, GUnforgeable, Match,
            MatchCase, New, Par, Receive, ReceiveBind, Send, Var, VarRef,
        };
        use models::rust::utils::new_gint_par;
        use pretty_assertions::assert_eq;

        use crate::rust::interpreter::pretty_printer::PrettyPrinter;

        fn gint(i: i64) -> Par { new_gint_par(i, Vec::new(), false) }

        fn expr(instance: ExprInstance) -> Expr {
            Expr {
                expr_instance: Some(instance),
            }
        }

        fn print_expr(instance: ExprInstance) -> String {
            PrettyPrinter::new().build_string_from_expr(&expr(instance))
        }

        fn print_par(par: &Par) -> String { PrettyPrinter::new().build_string_from_message(par) }

        #[test]
        fn binary_operators_print_with_their_symbols() {
            let (a, b) = (gint(1), gint(2));
            let cases: Vec<(ExprInstance, &str)> = vec![
                (
                    ExprInstance::EMultBody(EMult {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 * 2",
                ),
                (
                    ExprInstance::EDivBody(EDiv {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 / 2",
                ),
                (
                    ExprInstance::EModBody(EMod {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 % 2",
                ),
                (
                    ExprInstance::EPercentPercentBody(EPercentPercent {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 %% 2",
                ),
                (
                    ExprInstance::EPlusBody(EPlus {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 + 2",
                ),
                (
                    ExprInstance::EPlusPlusBody(EPlusPlus {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 ++ 2",
                ),
                (
                    ExprInstance::EMinusBody(EMinus {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 - 2",
                ),
                (
                    ExprInstance::EMinusMinusBody(EMinusMinus {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 - 2",
                ),
                (
                    ExprInstance::EAndBody(EAnd {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 && 2",
                ),
                (
                    ExprInstance::EOrBody(EOr {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 || 2",
                ),
                (
                    ExprInstance::EEqBody(EEq {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 == 2",
                ),
                (
                    ExprInstance::ENeqBody(ENeq {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 != 2",
                ),
                (
                    ExprInstance::EGtBody(EGt {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 > 2",
                ),
                (
                    ExprInstance::EGteBody(EGte {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 >= 2",
                ),
                (
                    ExprInstance::ELtBody(ELt {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 < 2",
                ),
                (
                    ExprInstance::ELteBody(ELte {
                        p1: Some(a.clone()),
                        p2: Some(b.clone()),
                    }),
                    "1 <= 2",
                ),
            ];

            for (instance, expected) in cases {
                assert_eq!(print_expr(instance), expected);
            }
        }

        #[test]
        fn unary_operators_and_matches_print() {
            assert_eq!(
                print_expr(ExprInstance::ENegBody(ENeg { p: Some(gint(1)) })),
                "-1"
            );
            assert_eq!(
                print_expr(ExprInstance::ENotBody(ENot { p: Some(gint(1)) })),
                "~1"
            );
            assert_eq!(
                print_expr(ExprInstance::EMatchesBody(EMatches {
                    target: Some(gint(1)),
                    pattern: Some(gint(2)),
                })),
                "(1 matches 2)"
            );
        }

        #[test]
        fn method_calls_print_target_name_and_arguments() {
            let method = ExprInstance::EMethodBody(EMethod {
                method_name: "add".to_string(),
                target: Some(gint(7)),
                arguments: vec![gint(1), gint(2)],
                locally_free: Vec::new(),
                connective_used: false,
            });
            assert_eq!(print_expr(method), "(7).add(1, 2)");
        }

        #[test]
        fn numeric_ground_types_print_with_suffixes() {
            assert_eq!(
                print_expr(ExprInstance::GByteArray(vec![0xDE, 0xAD])),
                "dead"
            );
            assert_eq!(
                print_expr(ExprInstance::GDouble(2.0f64.to_bits())),
                "2.0f64"
            );
            assert_eq!(
                print_expr(ExprInstance::GDouble(2.5f64.to_bits())),
                "2.5f64"
            );
            assert_eq!(
                print_expr(ExprInstance::GFloat32(2.0f32.to_bits())),
                "2.0f32"
            );
            assert_eq!(
                print_expr(ExprInstance::GFloat32(0.1f32.to_bits())),
                "0.1f32"
            );
            assert_eq!(print_expr(ExprInstance::GBigInt(vec![0x00, 0xFF])), "255n");
            assert_eq!(print_expr(ExprInstance::GBigInt(vec![])), "0n");
            assert_eq!(print_expr(ExprInstance::GUint64(5)), "5u64");
            assert_eq!(print_expr(ExprInstance::GInt32(-5)), "-5i32");
            assert_eq!(print_expr(ExprInstance::GUint32(5)), "5u32");
            assert_eq!(print_expr(ExprInstance::GUint16(65535)), "65535u16");
            assert_eq!(print_expr(ExprInstance::GUint8(255)), "255u8");
            assert_eq!(
                print_expr(ExprInstance::GUint64(u64::MAX)),
                "18446744073709551615u64"
            );
            assert_eq!(
                print_expr(ExprInstance::GBigRat(GBigRational {
                    numerator: vec![1],
                    denominator: vec![2],
                })),
                "1/2r"
            );
        }

        #[test]
        fn fixed_point_printing_covers_scales_and_signs() {
            let fp = |unscaled: Vec<u8>, scale: u32| {
                print_expr(ExprInstance::GFixedPoint(GFixedPoint { unscaled, scale }))
            };
            assert_eq!(fp(vec![5], 0), "5p0");
            assert_eq!(fp(vec![0x30, 0x39], 2), "123.45p2");
            assert_eq!(fp(vec![5], 3), "0.005p3");
            assert_eq!(fp(vec![0xFB], 3), "-0.005p3");
        }

        #[test]
        fn variables_print_by_kind_and_binding() {
            let printer = PrettyPrinter::new();
            assert_eq!(
                printer.build_string_from_var(&Var {
                    var_instance: Some(VarInstance::FreeVar(2)),
                }),
                "free2"
            );
            assert_eq!(
                printer.build_string_from_var(&Var {
                    var_instance: Some(VarInstance::Wildcard(Default::default())),
                }),
                "_"
            );
            assert_eq!(
                printer.build_string_from_var(&Var { var_instance: None }),
                "@Nil"
            );

            let mut bound = PrettyPrinter::new();
            bound.bound_shift = 1;
            assert_eq!(
                bound.build_string_from_var(&Var {
                    var_instance: Some(VarInstance::BoundVar(0)),
                }),
                "x0"
            );

            let mut new_bound = PrettyPrinter::new();
            new_bound.bound_shift = 1;
            new_bound.news_shift_indices = vec![0];
            assert_eq!(
                new_bound.build_string_from_var(&Var {
                    var_instance: Some(VarInstance::BoundVar(0)),
                }),
                "*x0"
            );
        }

        #[test]
        fn list_remainders_print_by_var_kind() {
            let list = |remainder: Option<Var>, ps: Vec<Par>| {
                print_expr(ExprInstance::EListBody(EList {
                    ps,
                    locally_free: Vec::new(),
                    connective_used: false,
                    remainder,
                }))
            };
            let free = Var {
                var_instance: Some(VarInstance::FreeVar(0)),
            };
            let bound = Var {
                var_instance: Some(VarInstance::BoundVar(0)),
            };
            let wildcard = Var {
                var_instance: Some(VarInstance::Wildcard(Default::default())),
            };

            assert_eq!(list(None, vec![]), "[]");
            assert_eq!(list(None, vec![gint(1), gint(2)]), "[1, 2]");
            assert_eq!(list(Some(free.clone()), vec![gint(1)]), "[1...free0]");
            assert_eq!(list(Some(free), vec![]), "[...free0]");
            assert_eq!(list(Some(bound), vec![gint(1)]), "[1...bound0]");
            assert_eq!(list(Some(wildcard), vec![gint(1)]), "[1..._]");
            assert_eq!(
                list(Some(Var { var_instance: None }), vec![gint(1)]),
                "[1...Nil]"
            );
        }

        #[test]
        fn tuples_pathmaps_and_zippers_print() {
            assert_eq!(
                print_expr(ExprInstance::ETupleBody(ETuple {
                    ps: vec![gint(1), gint(2)],
                    locally_free: Vec::new(),
                    connective_used: false,
                })),
                "(1, 2)"
            );

            let pathmap = EPathMap {
                ps: vec![gint(1)],
                locally_free: Vec::new(),
                connective_used: false,
                remainder: None,
            };
            assert_eq!(
                print_expr(ExprInstance::EPathmapBody(pathmap.clone())),
                "{|1|}"
            );

            assert_eq!(
                print_expr(ExprInstance::EZipperBody(EZipper {
                    pathmap: Some(pathmap.clone()),
                    current_path: vec![],
                    is_write_zipper: false,
                    locally_free: Vec::new(),
                    connective_used: false,
                })),
                "ReadZipper(at: [], {|1|})"
            );
            assert_eq!(
                print_expr(ExprInstance::EZipperBody(EZipper {
                    pathmap: Some(pathmap),
                    current_path: vec![],
                    is_write_zipper: true,
                    locally_free: Vec::new(),
                    connective_used: false,
                })),
                "WriteZipper(at: [], {|1|})"
            );
        }

        #[test]
        fn unforgeables_print_by_kind() {
            let print_unf = |instance: Option<UnfInstance>| {
                print_par(&Par {
                    unforgeables: vec![GUnforgeable {
                        unf_instance: instance,
                    }],
                    ..Default::default()
                })
            };

            assert_eq!(
                print_unf(Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1, 2] }))),
                "Unforgeable(0x0102)"
            );
            assert_eq!(
                print_unf(Some(UnfInstance::GDeployIdBody(GDeployId {
                    sig: vec![1, 2],
                }))),
                "DeployId(0x0102)"
            );
            assert_eq!(
                print_unf(Some(UnfInstance::GDeployerIdBody(GDeployerId {
                    public_key: vec![1, 2],
                }))),
                "DeployerId(0x0102)"
            );
            assert_eq!(
                print_unf(Some(UnfInstance::GSysAuthTokenBody(
                    GSysAuthToken::default()
                ))),
                format!("GSysAuthTokenBody({:?})", GSysAuthToken::default())
            );
            assert_eq!(print_unf(None), "Nil");
        }

        #[test]
        fn connectives_print_by_kind() {
            let print_conn = |instance: ConnectiveInstance| {
                print_par(&Par {
                    connectives: vec![Connective {
                        connective_instance: Some(instance),
                    }],
                    ..Default::default()
                })
            };

            assert_eq!(
                print_conn(ConnectiveInstance::ConnAndBody(ConnectiveBody {
                    ps: vec![gint(1), gint(2)],
                })),
                "{ 1 /\\ 2 }"
            );
            assert_eq!(
                print_conn(ConnectiveInstance::ConnOrBody(ConnectiveBody {
                    ps: vec![gint(1), gint(2)],
                })),
                "{ 1 \\/ 2 }"
            );
            assert_eq!(print_conn(ConnectiveInstance::ConnNotBody(gint(1))), "~{1}");
            assert_eq!(print_conn(ConnectiveInstance::ConnBool(true)), "Bool");
            assert_eq!(print_conn(ConnectiveInstance::ConnInt(true)), "Int");
            assert_eq!(print_conn(ConnectiveInstance::ConnString(true)), "String");
            assert_eq!(print_conn(ConnectiveInstance::ConnUri(true)), "Uri");
            assert_eq!(
                print_conn(ConnectiveInstance::ConnByteArray(true)),
                "ByteArray"
            );

            let mut printer = PrettyPrinter::new();
            printer.free_shift = 2;
            let var_ref = Par {
                connectives: vec![Connective {
                    connective_instance: Some(ConnectiveInstance::VarRefBody(VarRef {
                        index: 0,
                        depth: 1,
                    })),
                }],
                ..Default::default()
            };
            assert_eq!(printer.build_string_from_message(&var_ref), "=free1");
        }

        #[test]
        fn sends_print_with_persistence_markers() {
            let send = |persistent: bool| Par {
                sends: vec![Send {
                    chan: Some(gint(7)),
                    data: vec![gint(42), gint(43)],
                    persistent,
                    locally_free: Vec::new(),
                    connective_used: false,
                    params: None,
                }],
                ..Default::default()
            };
            assert_eq!(print_par(&send(false)), "7!(42, 43)");
            assert_eq!(print_par(&send(true)), "7!!(42, 43)");
        }

        #[test]
        fn new_prints_bound_variables_and_body() {
            let new_par = Par {
                news: vec![New {
                    bind_count: 2,
                    p: Some(Par::default()),
                    ..Default::default()
                }],
                ..Default::default()
            };
            assert_eq!(print_par(&new_par), "new x0, x1 in {\n  Nil\n}");
        }

        #[test]
        fn bundles_print_their_polarity() {
            let bundle = |write_flag: bool, read_flag: bool| Par {
                bundles: vec![Bundle {
                    body: Some(gint(7)),
                    write_flag,
                    read_flag,
                }],
                ..Default::default()
            };
            assert_eq!(print_par(&bundle(true, false)), "bundle+ {\n  7\n}");
            assert_eq!(print_par(&bundle(false, true)), "bundle- {\n  7\n}");
            assert_eq!(print_par(&bundle(false, false)), "bundle0 {\n  7\n}");
            assert_eq!(print_par(&bundle(true, true)), "bundle  {\n  7\n}");
        }

        #[test]
        fn match_prints_cases_with_braces() {
            let match_par = Par {
                matches: vec![Match {
                    target: Some(gint(1)),
                    cases: vec![MatchCase {
                        pattern: Some(Par {
                            exprs: vec![expr(ExprInstance::EVarBody(EVar {
                                v: Some(Var {
                                    var_instance: Some(VarInstance::Wildcard(Default::default())),
                                }),
                            }))],
                            ..Default::default()
                        }),
                        source: Some(Par::default()),
                        free_count: 0,
                        guard: None,
                    }],
                    locally_free: Vec::new(),
                    connective_used: false,
                }],
                ..Default::default()
            };
            let rendered = print_par(&match_par);
            // The target renders as an "<unprintable ...>" placeholder today:
            // the Match arm hands `&m.target` (an `Option<Par>`) to the
            // Any-based printer, which only downcasts `Par`. Asserting the
            // exact target fragment would bless that, so this test pins the
            // case structure around it instead.
            assert!(rendered.starts_with("match "), "got {rendered:?}");
            assert!(
                rendered.ends_with(" {\n    _ => {\n    Nil\n  }\n}"),
                "got {rendered:?}"
            );
        }

        #[test]
        fn receive_prints_binds_and_body() {
            let freevar_par = Par {
                exprs: vec![expr(ExprInstance::EVarBody(EVar {
                    v: Some(Var {
                        var_instance: Some(VarInstance::FreeVar(0)),
                    }),
                }))],
                ..Default::default()
            };
            let receive = |persistent: bool, peek: bool| Par {
                receives: vec![Receive {
                    binds: vec![ReceiveBind {
                        patterns: vec![freevar_par.clone()],
                        source: Some(Par::default()),
                        remainder: None,
                        free_count: 1,
                        cost_signature: None,
                        query_spec: None,
                    }],
                    body: Some(Par::default()),
                    persistent,
                    peek,
                    bind_count: 1,
                    locally_free: Vec::new(),
                    connective_used: false,
                    condition: None,
                }],
                ..Default::default()
            };
            assert_eq!(
                print_par(&receive(false, false)),
                "for( @{x0} <- @{Nil} ) {\n  Nil\n}"
            );
            assert_eq!(
                print_par(&receive(true, false)),
                "for( @{x0} <= @{Nil} ) {\n  Nil\n}"
            );
            assert_eq!(
                print_par(&receive(false, true)),
                "for( @{x0} <<- @{Nil} ) {\n  Nil\n}"
            );
        }

        #[test]
        fn parallel_components_join_with_pipes() {
            let par = Par {
                sends: vec![Send {
                    chan: Some(gint(7)),
                    data: vec![gint(42)],
                    persistent: false,
                    locally_free: Vec::new(),
                    connective_used: false,
                    params: None,
                }],
                exprs: vec![expr(ExprInstance::GInt(1))],
                ..Default::default()
            };
            assert_eq!(print_par(&par), "7!(42) |\n1");
        }

        #[test]
        fn channel_strings_quote_non_new_channels() {
            let mut printer = PrettyPrinter::new();
            assert_eq!(printer.build_channel_string(&gint(7)), "@{7}");

            let mut new_printer = PrettyPrinter::new();
            new_printer.bound_shift = 1;
            new_printer.news_shift_indices = vec![0];
            let bound_par = Par {
                exprs: vec![expr(ExprInstance::EVarBody(EVar {
                    v: Some(Var {
                        var_instance: Some(VarInstance::BoundVar(0)),
                    }),
                }))],
                ..Default::default()
            };
            assert_eq!(new_printer.build_channel_string(&bound_par), "x0");
        }

        #[test]
        fn fallbacks_render_placeholders_instead_of_panicking() {
            assert_eq!(print_par(&Par::default()), "Nil");
            assert_eq!(print_expr(ExprInstance::GBool(true)), "true");
            assert_eq!(
                PrettyPrinter::new().build_string_from_expr(&Expr {
                    expr_instance: None,
                }),
                "Nil"
            );

            let unknown = "not a message".to_string();
            let rendered = PrettyPrinter::new().build_string_from_message(&unknown);
            assert!(rendered.starts_with("<unprintable"));
        }
    }
}
