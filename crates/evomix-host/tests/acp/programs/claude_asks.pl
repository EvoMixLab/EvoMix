# The permission that the fake `claude` asks for. The program loads it, so it shares the subs of the
# program.
use strict;
use warnings;
use FakeClaude qw(turn_duration_row assistant_row user_result_row);
use JSON::PP qw(decode_json encode_json);

# Waits in its hook until somebody has decided, as Claude Code does, and runs a command after a yes. With an
# input in the answer, Claude Code could ask once more in its terminal. For `mkdir` it suggests what Claude Code
# suggests for a folder outside of the project.
sub ask_for {
    my ($tool, $input, $hook, $turn) = @_;
    my $number = $FakeClaude::PROMPTS;
    my $id = "toolu_ask_$number";
    my %asked = (%$turn, permission_mode => "default", tool_name => $tool, tool_input => $input);
    my %call = (%asked, tool_use_id => $id);
    transcript(assistant_row("row-ask-$number", "msg_ask_$number",
        [{ type => "tool_use", id => $id, name => $tool, input => $input }]));
    hook("PreToolUse", { %call, hook_event_name => "PreToolUse" });
    my @suggested = ($input->{command} // "") =~ /^mkdir / ? (
        { type => "addDirectories", directories => ["/added"], destination => "session" },
        { type => "setMode", mode => "acceptEdits", destination => "session" },
    ) : ();
    my $decision = decision_on($hook->{url}, {
        %asked, hook_event_name => "PermissionRequest", permission_suggestions => \@suggested,
    });
    record({ event => "decided", limit => $hook->{timeout}, decision => $decision });
    my $is_allowed = $decision->{behavior} eq "allow";
    my $output = $decision->{message};
    if ($is_allowed) {
        die "asks once more\n" if exists $decision->{updatedInput};
        $output = $tool eq "Bash" ? `$input->{command} 2>&1` : "No matches found";
        hook("PostToolUse", {
            %call, hook_event_name => "PostToolUse", tool_response => { stdout => $output },
        });
    }
    transcript(user_result_row("row-asked-$number", $id, !$is_allowed, $output));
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
