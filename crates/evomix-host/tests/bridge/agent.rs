//! The constants of Claude Code that the host relies on.

use evomix_host::{Agent, AgentKind, Choices, ClaudeCode, Setup, Version};

#[test]
fn claude_code_is_the_program_claude_and_takes_no_message_while_it_works() {
    assert_eq!(ClaudeCode::KIND, AgentKind::ClaudeCode);
    assert_eq!(ClaudeCode::PROGRAM, "claude");
    assert_eq!(ClaudeCode::LOWEST_VERSION, Version::new(2, 1, 335));
    let takes_while_working = ClaudeCode::TAKES_MESSAGES_WHILE_WORKING;
    assert!(!takes_while_working);
    assert_eq!(ClaudeCode::LONGEST_TEXT, 1 << 20);
}

#[test]
fn the_program_gets_no_arguments_because_the_server_starts_it() {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        choices: Choices::default(),
    };
    assert!(ClaudeCode::new().arguments(&setup).is_empty());
}
