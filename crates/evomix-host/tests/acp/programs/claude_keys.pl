# The input layer of the fake `claude`: the prompts and keys its terminal receives. The program
# loads it, so it shares the subs of the program and the variables $input and $held.
use strict;
use warnings;

our ($input, $held, $drop_keys, $never_accept, $stray_prompt, $exit_on_drop);
our ($working_said, $foreign_said, $unreadable_said, $own_work_said);
my $PASTE_START = "\x1b[200~";
my $PASTE_END = "\x1b[201~";

# Takes every prompt and key out of the input, in the order in which they came.
sub process_input {
    while (1) {
        strip_status_answers();
        if (defined(my $prompt = take_prompt(\$input))) {
            answer($prompt);
            next;
        }
        last unless defined(take_key(\$input));
    }
}

# Records and drops the status answers that Claude Code's terminal sent back.
sub strip_status_answers {
    while ($input =~ s/^(\x1b\]7501;\?:[^\x07\x1b]*(?:\x07|\x1b\\))//) {
        record({ event => "answered-again", text => $1 });
    }
}

# Takes one bracketed paste and its Enter out of the input, or returns undef until both are there.
sub take_prompt {
    my ($input) = @_;
    return undef unless index($$input, $PASTE_START) == 0;
    my $end = index($$input, $PASTE_END, length($PASTE_START));
    return undef if $end < 0;
    my $after = $end + length($PASTE_END);
    return undef if $after + 2 > length($$input);
    my $send = substr($$input, $after, 2);
    if ($send eq "\x18\r" && ($never_accept || $drop_keys > 0)) {
        # Claude Code drops the send key while it still reads a picture of the message: the
        # text stays in the box, and the key is taken out of the input.
        $drop_keys-- if $drop_keys > 0;
        record({ event => "dropped-key" });
        if ($ENV{FAKE_CLAUDE_WORKING_ON_DROP} && !$working_said) {
            # The terminal reports working, but the message never reaches the transcript.
            print "\x1b]7501;state=working:app=claude-code\x07";
            $working_said = 1;
        }
        if ($ENV{FAKE_CLAUDE_FOREIGN_ROW} && !$foreign_said) {
            # The person typed in the terminal while the message waited: a row of the person that is not the message.
            transcript({ type => "user", uuid => "row-foreign-1", promptId => "prompt-foreign",
                message => { role => "user", content => "Typed in the terminal." } });
            $foreign_said = 1;
        }
        if ($ENV{FAKE_CLAUDE_UNREADABLE_ON_DROP} && !$unreadable_said) {
            transcript_raw("{this line cannot be read");
            $unreadable_said = 1;
        }
        if ($ENV{FAKE_CLAUDE_OWN_WORK_ON_DROP} && !$own_work_said) {
            # Work Claude Code started itself ends while the message is still in the box.
            stop("prompt-own", "Own answer.");
            transcript({ type => "user", uuid => "row-own-user", promptId => "prompt-own",
                origin => { kind => "task-notification" },
                message => { role => "user", content => "A background task has finished." } });
            transcript(assistant_row("row-own-1", "msg_own_1", [{ type => "text", text => "Own answer." }]));
            transcript({ type => "system", subtype => "turn_duration", uuid => "row-own-duration", durationMs => 5, isMeta => JSON::PP::false() });
            $own_work_said = 1;
        }
        if ($ENV{FAKE_CLAUDE_OWN_WORK_DISPLAY_ON_DROP} && !$own_work_said) {
            # Work Claude Code started itself begins and ends while the message is still in the box.
            own_work_display_on_drop();
            $own_work_said = 1;
        }
        substr($$input, $after, 2, "");
        stray_prompt_hook() if $stray_prompt;
        if ($exit_on_drop) {
            if ($ENV{FAKE_CLAUDE_LEAVE_CHILD}) {
                # A program of Claude Code stays in its process group, so removing it takes the
                # supervisor seconds and the end is announced only after that.
                system("sh", "-c", "{ trap '' HUP; exec sleep 30; } </dev/null >/dev/null 2>&1 &");
            }
            print "fake stopped\n";
            record({ event => "exited" });
            exit 3;
        }
        return undef;
    }
    my $text = substr($$input, length($PASTE_START), $end - length($PASTE_START));
    utf8::decode($text);
    $text = $held . $text;
    $held = "";
    record({ event => "prompt", text => $text, send => ($send eq "\x18\r" ? "ctrl-x-cr" : unpack("H*", $send)), t => time() });
    substr($$input, 0, $after + 2, "");
    return $text;
}

# Takes the first key out of the input and records it with the time it came. Returns undef when the
# input starts with a paste or with an escape sequence that is not complete yet.
sub take_key {
    my ($input) = @_;
    return undef if $$input eq "" || index($$input, $PASTE_START) == 0;
    my ($name, $size);
    if ($$input =~ /^\x1b\[A/) {
        ($name, $size) = ("up", 3);
    } elsif ($$input =~ /^(\x1b\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e])/) {
        ($name, $size) = ("csi", length $1);
    } elsif ($$input =~ /^\x1b[\[\]]/) {
        return undef;
    } elsif ($$input =~ /^\x1b/) {
        ($name, $size) = ("esc", 1);
    } elsif ($$input =~ /^\x18\x13/) {
        ($name, $size) = ("ctrl-x-ctrl-s", 2);
    } elsif ($$input =~ /^\x18\r/) {
        ($name, $size) = ("ctrl-x-enter", 2);
    } elsif ($$input =~ /^\x03/) {
        ($name, $size) = ("ctrl-c", 1);
    } elsif ($$input =~ /^\x15/) {
        ($name, $size) = ("ctrl-u", 1);
    } elsif ($$input =~ /^\x0b/) {
        ($name, $size) = ("ctrl-k", 1);
    } elsif ($$input =~ /^\x19/) {
        ($name, $size) = ("ctrl-y", 1);
    } elsif ($$input =~ /^\r/) {
        ($name, $size) = ("enter", 1);
    } else {
        ($name, $size) = (sprintf("byte-%02x", ord($$input)), 1);
    }
    substr($$input, 0, $size, "");
    record({ event => "key", name => $name, t => time() });
    return $name;
}

# Waits for the next key and returns its name; returns undef once $until has passed.
sub wait_key {
    my ($until) = @_;
    while (1) {
        strip_status_answers();
        my $key = take_key(\$input);
        return $key if defined $key;
        my $timeout;
        if (defined $until) {
            $timeout = $until - time();
            return undef if $timeout <= 0;
        }
        my $rin = "";
        vec($rin, fileno(STDIN), 1) = 1;
        my $rout = $rin;
        my $ready = select($rout, undef, undef, $timeout);
        next if $ready <= 0;
        my $read = sysread(STDIN, my $chunk, 4096);
        exit 0 unless $read;
        $input .= $chunk;
    }
}

# Waits until a key that $stops accepts comes; the keys before it are recorded and ignored.
sub await_stop {
    my ($stops) = @_;
    while (1) {
        my $key = wait_key(undef);
        return if $stops->($key);
    }
}

# A stop that Claude Code shows: the end hook, then the rows of the answer and of the stop.
sub stop_with_answer {
    my ($prompt_id, $message_id, $row_id, $text) = @_;
    interrupt($prompt_id);
    write_rows(assistant_row($row_id, $message_id, [{ type => "text", text => $text }]), interrupt_row());
}

1;
