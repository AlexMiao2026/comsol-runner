# Embedded in comsolq. Only the current user's graphical login owns the engine.
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
fail() { print -u2 -- "$1"; exit 1; }
[[ -z ${COMSOLQ_HOME-} && -z ${COMSOLQ_REPLAY-} && $RUNNER_HOME = "$HOME/.comsol-runner" ]] ||
    fail "Login setup needs the default runner folder."
bin="$RUNNER_HOME/bin"
marker="$bin/.installed"
label=org.comsolq.engine
domain="gui/$(id -u)"
service="$domain/$label"
agents="$HOME/Library/LaunchAgents"
plist="$agents/$label.plist"
bundle="$bin/COMSOL runner.app"
app="$HOME/Applications/COMSOL runner.app"
profile="$HOME/.zprofile"
terminal='export PATH="$HOME/.comsol-runner/bin:$PATH" # comsolq'
[[ ! -L $RUNNER_HOME && ! -L $bin && ! -L $marker && ! -L $plist ]] || fail "A login path is a link."
[[ $RUNNER_ACTION = install || $RUNNER_ACTION = install-helper || -f $marker ]] || fail "The runner is not installed."

unload() {
    if launchctl print "$service" >/dev/null 2>&1; then
        launchctl bootout "$service"
    fi
}

remove_bundle() {
    [[ -d "$1" ]] || return 0
    [[ ! -L "$1" && ${1:A:h} = ${bin:A} && "$1" = "$bundle" ]] ||
        fail "Refusing to remove a bundle outside the program folder."
    /bin/rm -r -- "$1"
}

case $RUNNER_ACTION in
    disable)
        launchctl disable "$service"
        ;;
    start)
        launchctl enable "$service"
        if launchctl print "$service" >/dev/null 2>&1; then
            launchctl kickstart "$service"
        else
            launchctl bootstrap "$domain" "$plist"
        fi
        ;;
    install|install-helper)
        [[ -x "$RUNNER_WINDOW/Contents/MacOS/COMSOLRunner" ]] || fail "The window bundle is incomplete."
        if [[ $RUNNER_ACTION = install-helper ]]; then
            [[ ! -e $RUNNER_HOME && ! -L $RUNNER_HOME && ! -e $HOME/comsol-jobs && ! -L $HOME/comsol-jobs ]] ||
                fail "A helper needs new runner and job folders."
            [[ ${HOME:A} = "$HOME" && -O $HOME ]] || fail "Use your own home folder without links."
            for parent in "$HOME/Library" "$agents" "$HOME/Applications"; do
                [[ ! -L $parent && ( ! -e $parent || ( -d $parent && -O $parent ) ) ]] ||
                    fail "Use your own login folders without links."
            done
            if [[ -e $profile ]]; then
                [[ -f $profile && -O $profile && $(stat -f %l "$profile") = 1 ]] ||
                    fail "Use your own terminal profile without links."
            fi
            launchctl print "$domain" >/dev/null 2>&1 || fail "Sign in on the Mac before adding it."
        fi
        if [[ ! -f $marker ]]; then
            for target in "$plist" "$bundle" "$bin/comsolq" "$bin/comsolq-engine" "$app"; do
                [[ ! -e $target && ! -L $target ]] || fail "Already in use. $target"
            done
            if launchctl print "$service" >/dev/null 2>&1; then fail "The login name is already in use."; fi
        fi
        if [[ -L $app || -e $app ]]; then
            [[ -L $app && $(readlink "$app") = "$bundle" ]] || fail "The Applications shortcut is in use."
        fi
        [[ ! -L $profile ]] || fail "The terminal profile is a link."
        if [[ $RUNNER_ACTION = install-helper ]]; then
            mkdir -m 700 "$RUNNER_HOME"
            mkdir -m 700 "$bin"
            print -r -- helper > "$bin/.helper"
        else
            unload
        fi
        mkdir -p "$bin" "$agents" "$HOME/Applications"
        print -r -- comsolq > "$marker"
        stage="$(mktemp -d "$bin/.install.XXXXXX")"
        trap '[[ ${stage:A:h} = ${bin:A} && ! -L $stage ]] && /bin/rm -r -- "$stage"' EXIT
        install -m 755 "$RUNNER_CLI" "${RUNNER_CLI:h}/comsolq-engine" "$stage/"
        ditto "$RUNNER_WINDOW" "$stage/COMSOL runner.app"
        if [[ -d $bundle ]]; then mv "$bundle" "$stage/previous.app"; fi
        mv "$stage/COMSOL runner.app" "$bundle"
        mv -f "$stage/comsolq" "$stage/comsolq-engine" "$bin/"
        if [[ ! -L $app ]]; then ln -s "$bundle" "$app"; fi
        if ! grep -Fxq "$terminal" "$profile" 2>/dev/null; then
            printf '\n%s\n' "$terminal" >> "$profile"
            print -r -- comsolq > "$bin/.added-to-path"
        fi
        job="$stage/$label.plist"
        plutil -create xml1 "$job"
        plutil -insert Label -string "$label" "$job"
        if [[ -f "$bin/.helper" || -f "$RUNNER_HOME/helper.json" ]]; then
            plutil -insert ProgramArguments -json '["--login", "--helper"]' "$job"
        else
            plutil -insert ProgramArguments -json '["--login"]' "$job"
        fi
        # Some plutil versions insert at an array index even with -replace.
        plutil -insert ProgramArguments.0 -string "$bin/comsolq-engine" "$job"
        plutil -insert RunAtLoad -bool YES "$job"
        plutil -insert KeepAlive -dictionary "$job"
        plutil -insert KeepAlive.SuccessfulExit -bool NO "$job"
        plutil -insert AbandonProcessGroup -bool YES "$job"
        plutil -lint "$job"
        mv -f "$job" "$plist"
        ;;
    uninstall)
        unload
        launchctl enable "$service"
        if [[ -L $app && $(readlink "$app") = "$bundle" ]]; then rm "$app"; fi
        if [[ -f "$bin/.added-to-path" && -f $profile && ! -L $profile ]]; then
            sed -i '' '/^export PATH="\$HOME\/\.comsol-runner\/bin:\$PATH" # comsolq$/d' "$profile"
        fi
        remove_bundle "$bundle"
        rm -f "$plist" "$bin/comsolq" "$bin/comsolq-engine" "$bin/.added-to-path" "$bin/.helper" "$marker"
        ;;
    *) fail "Unknown login action." ;;
esac
