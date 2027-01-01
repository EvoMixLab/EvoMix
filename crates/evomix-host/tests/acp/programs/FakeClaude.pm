# The rows and the prompt scenarios of the fake Claude Code program.
package FakeClaude;

use strict;
use warnings;
use Exporter 'import';
use JSON::PP ();

our @EXPORT_OK = qw(
    user_prompt_row turn_duration_row error_row interrupt_row assistant_row user_result_row
    scenario
);

our $TRUE = JSON::PP::true;
our $FALSE = JSON::PP::false;
# How many prompts the fake has taken; the row names count with it.
our $PROMPTS = 0;
# A row that stands before the next prompt's user row, and a state=done held back for the next
# prompt; scenarios set them and the program reads them after the scenario.
our $LATE_ROW;
our $PENDING_DONE = 0;

sub user_prompt_row {
    my ($prompt_id, $text) = @_;
    main::transcript({
        type => "user", uuid => "row-prompt-$PROMPTS", promptId => $prompt_id,
        message => { role => "user", content => $text },
    });
}

sub turn_duration_row {
    return {
        type => "system", subtype => "turn_duration", uuid => "row-duration-$PROMPTS",
        durationMs => 5, isMeta => $FALSE,
    };
}

sub error_row {
    my ($error) = @_;
    return {
        type => "assistant", uuid => "row-error-$PROMPTS",
        message => {
            id => "msg_error_$PROMPTS", role => "assistant", model => "<synthetic>",
            content => [{ type => "text", text => "API Error: $error" }],
        },
        error => $error, isApiErrorMessage => $TRUE,
    };
}

sub interrupt_row {
    return {
        type => "user", uuid => "row-interrupt-$PROMPTS", promptId => "prompt-$PROMPTS",
        message => { role => "user", content => [{ type => "text", text => "[Request interrupted by user]" }] },
        rowSource => "harness",
    };
}

sub assistant_row {
    my ($uuid, $message_id, $content) = @_;
    return {
        type => "assistant", uuid => $uuid,
        message => {
            id => $message_id, model => "claude-fake", content => $content,
            usage => { input_tokens => 10, cache_creation_input_tokens => 0,
                       cache_read_input_tokens => 0, output_tokens => 5 },
        },
    };
}

sub user_result_row {
    my ($uuid, $tool_use_id, $is_error, $content) = @_;
    return {
        type => "user", uuid => $uuid,
        message => { content => [{
            type => "tool_result", tool_use_id => $tool_use_id,
            is_error => ($is_error ? $TRUE : $FALSE), content => $content,
        }] },
    };
}

# Display ids, transcript row uuids and message ids all differ, as they do in real transcripts.
my %SCENARIOS = (
    "out of order" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-order-1", 1, "second", 1);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-order-1", 0, "first ", 0);
        main::stop($c->{prompt_id}, "first second");
        main::write_rows(assistant_row("row-order-1", "msg_order_1", [{ type => "text", text => "first second" }]), turn_duration_row());
        main::done_report();
    },
    "slowly" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-slow-1", 0, "Part one. ", 0);
        main::wait_release();
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-slow-1", 1, "Part two.", 1);
        main::stop($c->{prompt_id}, "Part one. Part two.");
        main::write_rows(assistant_row("row-slow-1", "msg_slow_1", [{ type => "text", text => "Part one. Part two." }]), turn_duration_row());
        main::done_report();
    },
    "think" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-think-2", 0, "The answer is 42.", 1);
        main::stop($c->{prompt_id}, "The answer is 42.");
        main::write_rows(
            assistant_row("row-think-1", "msg_think_1", [{ type => "thinking", thinking => "Let me think." }]),
            assistant_row("row-think-2", "msg_think_1", [{ type => "text", text => "The answer is 42." }]),
            turn_duration_row());
        main::done_report();
    },
    "lose a batch" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-lose-1", 0, "Kept ", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-lose-1", 2, "", 1);
        main::stop($c->{prompt_id}, "Kept lost text.");
        main::write_rows(assistant_row("row-lose-1", "msg_lose_1", [{ type => "text", text => "Kept lost text." }]), turn_duration_row());
        main::done_report();
    },
    "use a tool" => sub {
        my ($c) = @_;
        main::transcript(assistant_row("row-tool-1", "msg_tool_1", [{
            type => "tool_use", id => "toolu_1", name => "Read",
            input => { file_path => "/tmp/read-me.txt" },
        }]));
        main::hook("PreToolUse", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => $c->{prompt_id}, permission_mode => "default",
            tool_name => "Read", tool_input => { file_path => "/tmp/read-me.txt" },
            tool_use_id => "toolu_1", hook_event_name => "PreToolUse",
        });
        main::hook("PostToolUse", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => $c->{prompt_id}, tool_name => "Read",
            tool_input => { file_path => "/tmp/read-me.txt" }, tool_use_id => "toolu_1",
            tool_response => "the file text", duration_ms => 3,
            hook_event_name => "PostToolUse",
        });
        main::transcript(user_result_row("row-tool-2", "toolu_1", 0, "the file text"));
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-tool-3", 0, "Done.", 1);
        main::stop($c->{prompt_id}, "Done.");
        main::write_rows(assistant_row("row-tool-3", "msg_tool_2", [{ type => "text", text => "Done." }]), turn_duration_row());
        main::done_report();
    },
    "use a server tool" => sub {
        my ($c) = @_;
        main::transcript(assistant_row("row-srv-1", "msg_srv_1", [{
            type => "server_tool_use", id => "srvu_1", name => "web_search",
            input => { query => "x" },
        }]));
        main::transcript(user_result_row("row-srv-2", "srvu_1", 0, "result text"));
        main::stop($c->{prompt_id}, undef);
        main::write_rows(turn_duration_row());
        main::done_report();
    },
    "refuse a tool" => sub {
        my ($c) = @_;
        my $input = { command => "rm -rf /", description => "Delete everything" };
        main::transcript(assistant_row("row-refuse-1", "msg_refuse_1", [{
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
        main::transcript(user_result_row("row-refuse-2", "toolu_refused", 1, "Permission rule denied Bash"));
        main::stop($c->{prompt_id}, undef);
        main::write_rows(turn_duration_row());
        main::done_report();
    },
    "refuse in transcript" => sub {
        my ($c) = @_;
        my $input = { command => "rm -rf /", description => "Delete everything" };
        main::transcript(assistant_row("row-reject-1", "msg_reject_1", [{
            type => "tool_use", id => "toolu_rejected", name => "Bash", input => $input,
        }]));
        main::transcript(user_result_row("row-reject-2", "toolu_rejected", 1,
            "<tool_use_error>InputValidationError: command is not allowed</tool_use_error>"));
        main::stop($c->{prompt_id}, undef);
        main::write_rows(turn_duration_row());
        main::done_report();
    },
    "rate limit" => sub {
        my ($c) = @_;
        main::stop_failure($c->{prompt_id}, "rate_limit", "API Error: Rate limit reached", undef);
        main::write_rows(error_row("rate_limit"));
    },
    "auth failure" => sub {
        my ($c) = @_;
        main::stop_failure($c->{prompt_id}, "authentication_failed", "OAuth token expired", undef);
        main::write_rows(error_row("authentication_failed"));
    },
    "cut answer" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-cut-1", 0, "line 1\nline 2\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-cut-1", 1, "", 1);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-cut-2", 0, "line 1\nline 2\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-cut-2", 1, "line 3\nline 4\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-cut-2", 2, "", 1);
        main::stop($c->{prompt_id}, "line 1\nline 2\nline 3\nline 4\n");
        main::write_rows(assistant_row("row-cut-1", "msg_cut_1", [{ type => "text", text => "line 1\nline 2\nline 3\nline 4\n" }]), turn_duration_row());
        main::done_report();
    },
    "error answer" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-error-1", 0, "line 1\nline 2\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-error-1", 1, "", 1);
        main::stop($c->{prompt_id}, "line 1\nline 2\nline 3\nline 4\n");
        main::write_rows(assistant_row("row-error-1", "msg_whole", [{ type => "text", text => "line 1\nline 2\nline 3\nline 4\n" }]), turn_duration_row());
        main::done_report();
    },
    "think break" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-thinkbreak-1", 0, "line 1\nline 2\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-thinkbreak-1", 1, "", 1);
        main::stop_failure($c->{prompt_id}, "server_error", "Connection lost mid-response", undef);
        main::write_rows(
            assistant_row("row-thinkbreak-1", "msg_thinkbreak_1", [{ type => "thinking", thinking => "A thought before the break." }]),
            error_row("server_error"));
    },
    "late answer" => sub {
        my ($c) = @_;
        main::transcript(assistant_row("row-late-1", "msg_late_1", [{ type => "text", text => "An answer only in the transcript." }]));
        main::wait_release();
        main::stop($c->{prompt_id}, "An answer only in the transcript.");
        main::write_rows(turn_duration_row());
        main::done_report();
    },
    "late display" => sub {
        my ($c) = @_;
        main::transcript(assistant_row("row-latedisplay-1", "msg_latedisplay_1", [{ type => "text", text => "The answer from the transcript." }]));
        main::wait_release();
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-latedisplay-1", 0, "The answer from the transcript.", 1);
        main::stop($c->{prompt_id}, "The answer from the transcript.");
        main::write_rows(turn_duration_row());
        main::done_report();
    },
    "max tokens" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-max-1", 0, "Partial", 0);
        main::stop_failure($c->{prompt_id}, "max_output_tokens", undef, "Partial answer");
        main::write_rows(
            assistant_row("row-max-1", "msg_max_1", [{ type => "text", text => "Partial answer" }]),
            error_row("max_output_tokens"));
    },
    "error in second block" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-block-1", 0, "line 0\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-block-1", 1, "line 1\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-block-1", 2, "line 2\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-block-1", 3, "line 0\n", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-block-1", 4, "", 1);
        main::stop_failure($c->{prompt_id}, "server_error", "Connection lost mid-response", undef);
        main::write_rows(
            assistant_row("row-block-1", "msg_block_1", [{ type => "text", text => "line 0\nline 1\nline 2\n" }]),
            error_row("server_error"));
    },
    "stop after answer" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-stop-1", 0, "Almost done.", 1);
        main::interrupt($c->{prompt_id});
        main::write_rows(assistant_row("row-stop-1", "msg_stop_1", [{ type => "text", text => "Almost done." }]), interrupt_row());
    },
    "stop before answer" => sub {
        my ($c) = @_;
        main::interrupt($c->{prompt_id});
    },
    "stop then goes on" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-goon-1", 0, "Still working", 0);
        main::stop($c->{prompt_id}, "Still working");
        main::await_stop(sub { $_[0] eq "ctrl-c" });
        main::stop_with_answer($c->{prompt_id}, "msg_goon_1", "row-goon-1", "Stopped after a Stop.");
    },
    "stop then late answer" => sub {
        my ($c) = @_;
        main::interrupt($c->{prompt_id});
        $LATE_ROW = assistant_row("row-late-stop-1", "msg_late_stop_1", [{ type => "text", text => "Late answer." }]);
    },
    "stop then late thought" => sub {
        my ($c) = @_;
        main::interrupt($c->{prompt_id});
        $LATE_ROW = assistant_row("row-late-thought-1", "msg_late_thought_1", [
            { type => "thinking", thinking => "A late thought." },
            { type => "tool_use", id => "toolu_late", name => "Read", input => { file_path => "/tmp/late.txt" } },
        ]);
    },
    "stop then late thought later" => sub {
        my ($c) = @_;
        main::interrupt($c->{prompt_id});
        select(undef, undef, undef, 1.0);
        main::transcript(assistant_row("row-late-idle-1", "msg_late_idle_1", [
            { type => "thinking", thinking => "A late thought." },
            { type => "tool_use", id => "toolu_late_idle", name => "Read", input => { file_path => "/tmp/late.txt" } },
        ]));
        main::record({ event => "late-row-written" });
    },
    "own work open" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-open-1", 0, "Opened.", 1);
        main::stop($c->{prompt_id}, "Opened.");
        main::write_rows(assistant_row("row-open-1", "msg_open_1", [{ type => "text", text => "Opened." }]), turn_duration_row());
        main::done_report();
        # Work Claude Code starts itself begins: its user row and its first rows, without its end.
        main::transcript({ type => "user", uuid => "row-own-user", promptId => "prompt-own",
            origin => { kind => "task-notification" },
            message => { role => "user", content => "A background task has finished." } });
        main::transcript(assistant_row("row-own-1", "msg_own_1", [{ type => "text", text => "Own start." }]));
        main::record({ event => "own-work-open" });
    },
    "row before stop" => sub {
        my ($c) = @_;
        # The rows of the turn reach EvoMix before its Stop hook does.
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-rowstop-1", 0, "Row first.", 1);
        main::write_rows(assistant_row("row-rowstop-1", "msg_rowstop_1", [{ type => "text", text => "Row first." }]), turn_duration_row());
        main::stop($c->{prompt_id}, "Row first.");
        main::done_report();
    },
    "own work soon" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-own-1", 0, "Hello from the fake.", 1);
        main::stop($c->{prompt_id}, "Hello from the fake.");
        main::write_rows(assistant_row("row-own-0", "msg_own_0", [{ type => "text", text => "Hello from the fake." }]), turn_duration_row());
        main::done_report();
        select(undef, undef, undef, 0.3);
        # Work Claude Code starts itself: its own user row, its rows, its last row, and a late row.
        main::transcript({ type => "user", uuid => "row-own-user", promptId => "prompt-own",
            origin => { kind => "task-notification" },
            message => { role => "user", content => "A background task has finished." } });
        main::transcript(assistant_row("row-own-1", "msg_own_1", [
            { type => "thinking", thinking => "An own thought." },
            { type => "tool_use", id => "toolu_own", name => "Read", input => { file_path => "/tmp/own.txt" } },
            { type => "text", text => "Own answer." },
        ]));
        main::transcript(user_result_row("row-own-result", "toolu_own", $FALSE, "own contents"));
        main::transcript({ type => "system", subtype => "turn_duration", uuid => "row-own-duration", durationMs => 5, isMeta => $FALSE });
        main::transcript(assistant_row("row-own-late", "msg_own_late", [{ type => "thinking", thinking => "A late own thought." }]));
        main::record({ event => "own-work-written" });
    },
    "unreadable line" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-unreadable-1", 0, "Shown answer.", 1);
        main::stop($c->{prompt_id}, "Shown answer.");
        select(undef, undef, undef, 0.1);
        main::transcript_raw("{this line cannot be read");
        main::transcript(turn_duration_row());
        main::done_report();
    },
    "cannot save" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-nosave-1", 0, "Shown but not saved.", 1);
        main::stop($c->{prompt_id}, "Shown but not saved.");
        main::done_report();
    },
    "transcript unreadable" => sub {
        my ($c) = @_;
        unlink($c->{transcript});
        mkdir($c->{transcript});
    },
    "late done" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-latedone-1", 0, "Done but late.", 1);
        main::stop($c->{prompt_id}, "Done but late.");
        main::write_rows(assistant_row("row-latedone-1", "msg_latedone_1", [{ type => "text", text => "Done but late." }]), turn_duration_row());
        # The report is held back until the next message arrives: the turn before reports done
        # after the next turn began, as Claude Code can.
        $PENDING_DONE = 1;
    },
    "running until ctrl-c" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-run-1", 0, "Half answer", 0);
        main::await_stop(sub { $_[0] eq "ctrl-c" });
        main::stop_with_answer($c->{prompt_id}, "msg_run_1", "row-run-1", "Half answer, then the rest.");
    },
    "running until esc" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-esc-1", 0, "Half answer", 0);
        main::await_stop(sub { $_[0] eq "esc" });
        main::stop_with_answer($c->{prompt_id}, "msg_esc_1", "row-esc-1", "Half answer, then the rest.");
    },
    "running until second ctrl-c" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-twice-1", 0, "Half answer", 0);
        my $presses = 0;
        main::await_stop(sub { $_[0] eq "ctrl-c" && ++$presses == 2 });
        main::stop_with_answer($c->{prompt_id}, "msg_twice_1", "row-twice-1", "Half answer, then the rest.");
    },
    "running with nothing shown" => sub {
        my ($c) = @_;
        main::await_stop(sub { $_[0] eq "ctrl-c" });
        main::interrupt($c->{prompt_id});
    },
    "running forever" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-forever-1", 0, "Half answer", 0);
        main::await_stop(sub { 0 });
    },
    "slow answer" => sub {
        my ($c) = @_;
        select(undef, undef, undef, 5.5);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-slowanswer-1", 0, "Slow answer.", 1);
        main::stop($c->{prompt_id}, "Slow answer.");
        main::write_rows(assistant_row("row-slowanswer-1", "msg_slowanswer_1", [{ type => "text", text => "Slow answer." }]), turn_duration_row());
        main::done_report();
    },
    "own work with hooks" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-ownhooks-1", 0, "First answer.", 1);
        main::stop($c->{prompt_id}, "First answer.");
        main::write_rows(assistant_row("row-ownhooks-1", "msg_ownhooks_1", [{ type => "text", text => "First answer." }]), turn_duration_row());
        main::done_report();
        select(undef, undef, undef, 0.2);
        # Work Claude Code starts itself: its own prompt, its text and its end.
        main::hook("UserPromptSubmit", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => "prompt-own", prompt => "A background task has finished.",
            hook_event_name => "UserPromptSubmit",
        });
        main::transcript({ type => "user", uuid => "row-ownhooks-user", promptId => "prompt-own",
            origin => { kind => "task-notification" },
            message => { role => "user", content => "A background task has finished." } });
        main::message_display("prompt-own", "turn-own", "display-own-1", 0, "Own ", 0);
        main::message_display("prompt-own", "turn-own", "display-own-1", 1, "answer.", 1);
        main::transcript(assistant_row("row-own-1", "msg_own_1", [{ type => "text", text => "Own answer." }]));
        main::stop("prompt-own", "Own answer.");
        main::write_rows({ type => "system", subtype => "turn_duration", uuid => "row-own-duration",
            durationMs => 5, isMeta => $FALSE });
        main::record({ event => "own-work-done" });
    },
    "own work with late display" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-ownlate-1", 0, "First answer.", 1);
        main::stop($c->{prompt_id}, "First answer.");
        main::write_rows(assistant_row("row-ownlate-1", "msg_ownlate_1", [{ type => "text", text => "First answer." }]), turn_duration_row());
        main::done_report();
        select(undef, undef, undef, 0.2);
        main::hook("UserPromptSubmit", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => "prompt-own", prompt => "A background task has finished.",
            hook_event_name => "UserPromptSubmit",
        });
        main::transcript({ type => "user", uuid => "row-ownlate-user", promptId => "prompt-own",
            origin => { kind => "task-notification" },
            message => { role => "user", content => "A background task has finished." } });
        main::message_display("prompt-own", "turn-own", "display-ownlate-2", 0, "Own answer.", 1);
        main::transcript(assistant_row("row-ownlate-2", "msg_ownlate_2", [{ type => "text", text => "Own answer." }]));
        main::stop("prompt-own", "Own answer.");
        main::write_rows({ type => "system", subtype => "turn_duration", uuid => "row-ownlate-duration",
            durationMs => 5, isMeta => $FALSE });
        main::record({ event => "own-work-late-done" });
        main::wait_release();
        # A late display batch of the own turn that has ended begins nothing.
        main::message_display("prompt-own", "turn-own", "display-ownlate-3", 0, "Late.", 1);
        main::record({ event => "late-display-sent" });
    },
    "own work fails" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-ownfail-1", 0, "First answer.", 1);
        main::stop($c->{prompt_id}, "First answer.");
        main::write_rows(assistant_row("row-ownfail-1", "msg_ownfail_1", [{ type => "text", text => "First answer." }]), turn_duration_row());
        main::done_report();
        select(undef, undef, undef, 0.2);
        main::hook("UserPromptSubmit", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => "prompt-own", prompt => "A loop runs.",
            hook_event_name => "UserPromptSubmit",
        });
        main::transcript({ type => "user", uuid => "row-ownfail-user", promptId => "prompt-own",
            origin => { kind => "loop" },
            message => { role => "user", content => "A loop runs." } });
        main::stop_failure("prompt-own", "rate_limit", "API Error: Rate limit reached", undef);
        main::write_rows(error_row("rate_limit"));
        main::record({ event => "own-work-failed" });
    },
    "own work until ctrl-c" => sub {
        my ($c) = @_;
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-ownloop-1", 0, "Ready.", 1);
        main::stop($c->{prompt_id}, "Ready.");
        main::write_rows(assistant_row("row-ownloop-0", "msg_ownloop_0", [{ type => "text", text => "Ready." }]), turn_duration_row());
        main::done_report();
        select(undef, undef, undef, 0.2);
        main::hook("UserPromptSubmit", {
            session_id => $c->{session}, transcript_path => $c->{transcript}, cwd => $c->{cwd},
            prompt_id => "prompt-own", prompt => "A loop runs.",
            hook_event_name => "UserPromptSubmit",
        });
        main::transcript({ type => "user", uuid => "row-ownloop-user", promptId => "prompt-own",
            origin => { kind => "loop" },
            message => { role => "user", content => "A loop runs." } });
        main::message_display("prompt-own", "turn-own", "display-ownloop-2", 0, "Own half", 0);
        main::transcript(assistant_row("row-ownloop-1", "msg_ownloop_1", [{ type => "text", text => "Own half" }]));
        main::record({ event => "own-work-running" });
        main::await_stop(sub { $_[0] eq "ctrl-c" });
        main::stop_with_answer("prompt-own", "msg_ownloop_2", "row-ownloop-2", "Own half, then the rest.");
        main::record({ event => "own-work-stopped" });
    },
    "" => sub {
        my ($c) = @_;
        select(undef, undef, undef, ($ENV{FAKE_CLAUDE_TURN_MS} // 0) / 1000);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-hello-1", 0, "Hello ", 0);
        main::message_display($c->{prompt_id}, $c->{turn_id}, "display-hello-1", 1, "from the fake.", 1);
        main::stop($c->{prompt_id}, "Hello from the fake.");
        main::write_rows(assistant_row("row-hello-1", "msg_hello_1", [{ type => "text", text => "Hello from the fake." }]), turn_duration_row());
        main::done_report();
    },
);

# Answers the prompt `$text` with the scenario it names, or the plain answer.
sub scenario {
    my ($text, $ctx) = @_;
    my $run = $SCENARIOS{$text} // $SCENARIOS{""};
    $run->($ctx);
}

1;
