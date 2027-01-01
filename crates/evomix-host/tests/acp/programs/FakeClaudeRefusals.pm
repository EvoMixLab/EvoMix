# The scenarios in which the fake Claude Code program refuses a tool call, by prompt text.
# FakeClaude loads this file, so it calls FakeClaude's helpers by their full names, not by import.
package FakeClaudeRefusals;

use strict;
use warnings;

sub scenarios {
    return (
        "refuse a tool" => sub {
            my ($c) = @_;
            my $input = { command => "rm -rf /", description => "Delete everything" };
            main::transcript(FakeClaude::assistant_row("row-refuse-1", "msg_refuse_1", [{
                type => "tool_use", id => "toolu_refused", name => "Bash", input => $input,
            }]));
            main::hook("PreToolUse", {
                session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
                prompt_id => $c->{prompt_id}, permission_mode => "default",
                tool_name => "Bash", tool_input => $input,
                tool_use_id => "toolu_refused", hook_event_name => "PreToolUse",
            });
            main::hook("PermissionDenied", {
                session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
                prompt_id => $c->{prompt_id}, permission_mode => "default",
                tool_name => "Bash", tool_input => $input,
                tool_use_id => "toolu_refused", reason => "Permission rule denied Bash",
                hook_event_name => "PermissionDenied",
            });
            main::transcript(FakeClaude::user_result_row("row-refuse-2", "toolu_refused", 1, "Permission rule denied Bash"));
            main::stop($c->{prompt_id}, undef);
            main::write_rows(FakeClaude::turn_duration_row());
            main::done_report();
        },
        "refuse in transcript" => sub {
            my ($c) = @_;
            my $input = { command => "rm -rf /", description => "Delete everything" };
            main::transcript(FakeClaude::assistant_row("row-reject-1", "msg_reject_1", [{
                type => "tool_use", id => "toolu_rejected", name => "Bash", input => $input,
            }]));
            main::transcript(FakeClaude::user_result_row("row-reject-2", "toolu_rejected", 1,
                "<tool_use_error>InputValidationError: command is not allowed</tool_use_error>"));
            main::stop($c->{prompt_id}, undef);
            main::write_rows(FakeClaude::turn_duration_row());
            main::done_report();
        },
    );
}

1;
