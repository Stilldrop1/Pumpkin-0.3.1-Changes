//! Methods of the remote control that mods answer.
use super::rpc::RpcError;
use crate::mods::hooks::Call;
use crate::mods::questions::{REMOTE_CALL, ask_mods};
use crate::mods::{Answer, Mods};
use serde_json::Value;

/// Calls a method that the server does not have. It can belong to a mod if it is not from Minecraft.
pub(super) fn call(
    mods: Option<&dyn Mods>,
    method: &str,
    params: Option<&Value>,
) -> Result<Value, RpcError> {
    let own = !method.starts_with("minecraft:") && !method.starts_with("pumpkin:");
    if let Some(mods) = mods.filter(|_| own) {
        let params = params.map(Value::to_string).unwrap_or_default();
        let data = |call: Call| call.with(&method.to_owned()).with(&params);
        let (answer, result) = ask_mods(Some(mods), REMOTE_CALL, data, String::new());
        match answer {
            Answer::Yes => {
                return serde_json::from_str(&result).map_err(|error| {
                    RpcError::internal_error(Some(format!(
                        "The result of {method} is no JSON: {error}"
                    )))
                });
            }
            Answer::No => return Err(RpcError::invalid_params(Some(result))),
            Answer::Usual => {}
        }
    }
    Err(RpcError::method_not_found(Some(format!(
        "Method not found: {method}"
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::questions::tests::{Answers, bytes};
    use serde_json::json;

    #[test]
    fn mods_have_their_own_methods() {
        let ask = |answer, result: &str, method| {
            let mods = Answers {
                answers: vec![(REMOTE_CALL, answer, bytes(&result.to_owned()))],
                news: std::sync::Mutex::default(),
            };
            call(Some(&mods), method, Some(&json!([1])))
        };
        let error = |result: Result<Value, RpcError>| result.err().map(|error| error.code);
        let good = ask(Answer::Yes, r#"{"stick": 3}"#, "shop:prices");
        assert_eq!(good.ok(), Some(json!({"stick": 3})));
        assert_eq!(error(ask(Answer::Yes, "{", "shop:prices")), Some(-32603));
        assert_eq!(error(ask(Answer::No, "why", "shop:prices")), Some(-32602));
        assert_eq!(error(ask(Answer::Usual, "", "shop:prices")), Some(-32601));
        assert_eq!(error(ask(Answer::Yes, "1", "minecraft:no")), Some(-32601));
        assert_eq!(error(call(None, "shop:prices", None)), Some(-32601));
    }
}
