//! Sessions in databases have these forms, so a change here makes them unreadable. Each kind stands
//! here once with everything that it can leave out, and once without it.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Error;

use super::*;
use crate::Event;

/// A form that is read and written again has to be the same.
fn keeps<T: DeserializeOwned + Serialize>(forms: &[&str]) -> Result<(), Error> {
    for form in forms {
        let value: T = serde_json::from_str(form)?;
        assert_eq!(serde_json::to_string(&value)?, *form);
    }
    Ok(())
}

#[test]
fn every_request_keeps_its_stored_form() -> Result<(), Error> {
    keeps::<Event>(&[
        r#"{"type":"asked","data":{"id":"7","request":{"refusals":{},"about":{"type":"terminal"}}}}"#,
        r#"{"type":"asked","data":{"id":"7","request":{"subagent":"Explore","call":"t1","reason":"To test it","refusals":{"ends_turn":true,"goes_on":true,"with_reason":true},"about":{"type":"approval","data":{"action":{"type":"read","data":"/a"}}}}}}"#,
    ])?;
    keeps::<About>(&[
        r#"{"type":"approval","data":{"action":{"type":"read","data":"/a"},"details":[{"name":"limit","value":"5"}],"grants":[{"type":"same_files"}],"only_subagent":true}}"#,
        r#"{"type":"questions","data":{"questions":[{"text":"Why?","input":{"type":"yes_no","data":{}}}]}}"#,
        r#"{"type":"questions","data":{"server":"github","message":"Hello","questions":[{"title":"Reason","text":"Why?","is_needed":true,"input":{"type":"yes_no","data":{"preset":false}}}]}}"#,
        r#"{"type":"page","data":{"server":"github","message":"Sign in","address":"https://a.b"}}"#,
    ])
}

#[test]
fn every_action_keeps_its_stored_form() -> Result<(), Error> {
    keeps::<Action>(&[
        r#"{"type":"command","data":{"command":"ls","folder":"/a"}}"#,
        r#"{"type":"command","data":{"command":"ls","folder":"/a","shell":"/bin/zsh","rights":[{"type":"network"}]}}"#,
        r#"{"type":"input","data":{"text":"yes","program":"npm init"}}"#,
        r#"{"type":"files","data":[{"path":"/a","kind":{"type":"change"},"difference":"@@"}]}"#,
        r#"{"type":"files","data":[{"path":"/a","leads_to":"/b","is_outside":true,"kind":{"type":"move","data":{"to":"/c"}},"difference":"","not_compared":"not_found"}]}"#,
        r#"{"type":"files","data":[{"path":"/a","kind":{"type":"create"},"difference":"","not_compared":"too_big"},{"path":"/b","kind":{"type":"delete"},"difference":"","not_compared":"not_text"}]}"#,
        r#"{"type":"files","data":[{"path":"/c","kind":{"type":"change"},"difference":"","not_compared":"not_readable"}]}"#,
        r#"{"type":"files","data":[{"path":"/c","kind":{"type":"change"},"difference":"-a\n+b\n","not_compared":"unclear"}]}"#,
        r#"{"type":"files","data":[{"path":"/c","kind":{"type":"replace"},"difference":"+a","not_compared":"too_big"}]}"#,
        r#"{"type":"fetch","data":{"address":"https://a.b"}}"#,
        r#"{"type":"connect","data":{"host":"a.b","protocol":"https"}}"#,
        r#"{"type":"tool","data":{"name":"Skill"}}"#,
        r#"{"type":"tool","data":{"server":"github","name":"create_issue","about":"Creates one","input":[{"name":"title","value":"x"}]}}"#,
        r#"{"type":"rights","data":[{"type":"read","data":{"type":"path","data":"/a"}},{"type":"write","data":{"type":"temporary"}},{"type":"closed","data":{"type":"pattern","data":"*.env"}}]}"#,
        r#"{"type":"plan","data":{"text":"1. Go"}}"#,
        r#"{"type":"plan","data":{"text":"1. Go","file":"/a.md"}}"#,
    ])
}

#[test]
fn a_move_keeps_where_it_leads() -> Result<(), Error> {
    keeps::<Action>(&[
        r#"{"type":"files","data":[{"path":"/a","kind":{"type":"move","data":{"to":"/c","leads_to":"/d"}},"difference":""}]}"#,
    ])
}

#[test]
fn every_place_and_grant_keeps_its_stored_form() -> Result<(), Error> {
    keeps::<Place>(&[
        r#"{"type":"whole_disk"}"#,
        r#"{"type":"system_files"}"#,
        r#"{"type":"project","data":{}}"#,
        r#"{"type":"project","data":{"folder":"docs"}}"#,
        r#"{"type":"other","data":":new_place"}"#,
    ])?;
    keeps::<Grant>(&[
        r#"{"type":"same_command","data":{}}"#,
        r#"{"type":"same_command","data":{"folder":"/a"}}"#,
        r#"{"type":"same_address"}"#,
        r#"{"type":"same_tool"}"#,
        r#"{"type":"same_rights"}"#,
        r#"{"type":"rules","data":["Bash(npm run test:*)"]}"#,
        r#"{"type":"file_changes","data":{}}"#,
        r#"{"type":"file_changes","data":{"folders":["/a"],"commands":["mkdir"]}}"#,
        r#"{"type":"folders","data":["/a"]}"#,
        r#"{"type":"more_folders","data":["/a"]}"#,
    ])
}

#[test]
fn every_question_keeps_its_stored_form() -> Result<(), Error> {
    keeps::<Input>(&[
        r#"{"type":"choice","data":{"options":[{"label":"One"}]}}"#,
        r#"{"type":"choice","data":{"options":[{"label":"One","about":"Fast","preview":"+--+"}],"several":true,"own_text":true,"limits":{"least":1,"most":2},"preset":[0]}}"#,
        r#"{"type":"text","data":{}}"#,
        r#"{"type":"text","data":{"secret":true,"form":"email","limits":{"least":8},"preset":"a@b"}}"#,
        r#"{"type":"number","data":{}}"#,
        r#"{"type":"number","data":{"whole":true,"least":1,"most":18446744073709551615,"preset":2.5}}"#,
        r#"{"type":"yes_no","data":{"preset":true}}"#,
    ])
}

#[test]
fn every_answer_and_withdrawal_keeps_its_stored_form() -> Result<(), Error> {
    keeps::<Event>(&[
        r#"{"type":"answered","data":{"id":"7","answer":{"type":"allow","data":{}}}}"#,
        r#"{"type":"answered","data":{"id":"7","answer":{"type":"allow","data":{"grants":[0,2]}}}}"#,
        r#"{"type":"answered","data":{"id":"7","answer":{"type":"refuse","data":{}}}}"#,
        r#"{"type":"answered","data":{"id":"7","answer":{"type":"refuse","data":{"reason":"We use pnpm","goes_on":true}}}}"#,
        r#"{"type":"answered","data":{"id":"7","answer":{"type":"reply","data":[null,{"type":"hidden"},{"type":"yes_no","data":true},{"type":"number","data":18446744073709551615},{"type":"choice","data":{"places":[1]}},{"type":"choice","data":{"own":"x"}},{"type":"text","data":""}]}}}"#,
        r#"{"type":"withdrawn","data":{"id":"7","why":"elsewhere"}}"#,
        r#"{"type":"withdrawn","data":{"id":"7","why":"over"}}"#,
        r#"{"type":"withdrawn","data":{"id":"7","why":"expired"}}"#,
    ])
}
