# The permission that the fake `claude` asks for. The program loads it, so it shares the subs of the
# program.
use strict;
use warnings;
use FakeClaude qw(turn_duration_row assistant_row user_result_row);
use JSON::PP qw(decode_json encode_json);

# Waits in its hook until somebody has decided, as Claude Code does, and runs the command after a yes.
sub ask_to_run {
    my ($command, $url, $turn) = @_;
    my $input = { command => $command };
    my %asked = (%$turn, permission_mode => "default", tool_name => "Bash", tool_input => $input);
    my %call = (%asked, tool_use_id => "toolu_ask");
    transcript(assistant_row("row-ask-1", "msg_ask_1",
        [{ type => "tool_use", id => "toolu_ask", name => "Bash", input => $input }]));
    hook("PreToolUse", { %call, hook_event_name => "PreToolUse" });
    my $decision = decision_on($url, {
        %asked, hook_event_name => "PermissionRequest", permission_suggestions => [],
    });
    my $is_allowed = $decision->{behavior} eq "allow";
    my $output = $decision->{message};
    if ($is_allowed) {
        $output = `$decision->{updatedInput}{command} 2>&1`;
        hook("PostToolUse", {
            %call, hook_event_name => "PostToolUse", tool_response => { stdout => $output },
        });
    }
    transcript(user_result_row("row-ask-2", "toolu_ask", !$is_allowed, $output));
    stop($turn->{prompt_id}, undef);
    write_rows(turn_duration_row());
    done_report();
}

sub decision_on {
    my ($url, $request) = @_;
    my $body = "$ENV{FAKE_CLAUDE_RECORD}.request";
    open(my $file, ">", $body) or die "request: $!\n";
    print {$file} encode_json($request);
    close $file;
    open(my $curl, "-|", "curl", "-sS", "-X", "POST", "-H", "Content-Type: application/json",
        "--data-binary", "\@$body", $url) or die "curl: $!\n";
    local $/;
    my $reply = decode_json(<$curl>);
    close $curl;
    return $reply->{hookSpecificOutput}{decision};
}

1;
