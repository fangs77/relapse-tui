#!/usr/bin/env bash
set -Eeuo pipefail

SCRIPT_PATH="$(readlink -f -- "${BASH_SOURCE[0]}")"
PROJECT_DIR="$(cd -- "$(dirname -- "$SCRIPT_PATH")" && pwd)"
APP_NAME="relapse-tui"
BINARY="$PROJECT_DIR/target/release/$APP_NAME"
STAMP="$PROJECT_DIR/target/.launch-build-fingerprint"
INSTALL_NAME="/usr/local/bin/$APP_NAME"

step() { printf '[relapse-tui] %s\n' "$*"; }
fail() { printf '[relapse-tui] ERROR: %s\n' "$*" >&2; exit 1; }

for tool in git cargo rustc sha256sum readlink cut cat install mv cmp; do
    command -v "$tool" >/dev/null 2>&1 || fail "'$tool' is missing. Install it, then rerun this script."
done
step "Required tools found: $(rustc --version); $(cargo --version)"

[[ -f "$PROJECT_DIR/Cargo.toml" ]] || fail "Cargo.toml not found in $PROJECT_DIR"
[[ -d "$PROJECT_DIR/.git" ]] || fail "This project checkout has no .git directory"

cd "$PROJECT_DIR"
UPDATED=0
UPSTREAM=""
BRANCH="$(git branch --show-current)"
REMOTE="$(git config --get "branch.${BRANCH}.remote" || true)"
[[ -n "$REMOTE" ]] || REMOTE=origin

if [[ "$REMOTE" != "." ]] && git remote get-url "$REMOTE" >/dev/null 2>&1; then
    if git fetch --quiet "$REMOTE"; then
        UPSTREAM="$(git rev-parse --abbrev-ref --symbolic-full-name '@{upstream}' 2>/dev/null || true)"
        if [[ -n "$UPSTREAM" ]]; then
            LOCAL_HEAD="$(git rev-parse HEAD)"
            REMOTE_HEAD="$(git rev-parse "$UPSTREAM")"
            if [[ "$LOCAL_HEAD" == "$REMOTE_HEAD" ]]; then
                step "GitHub check complete: already up to date."
            elif git merge-base --is-ancestor HEAD "$UPSTREAM"; then
                DIRTY=0
                while IFS= read -r status_line; do
                    changed_path="${status_line:3}"
                    [[ "$changed_path" == "launch.sh" ]] || DIRTY=1
                done < <(git status --porcelain --untracked-files=all)

                if (( DIRTY )); then
                    step "GitHub has newer commits, but local edits are present; keeping them and skipping the pull."
                elif git merge --ff-only "$UPSTREAM" >/dev/null; then
                    UPDATED=1
                    step "Pulled the latest GitHub commits (fast-forward)."
                else
                    step "Could not fast-forward safely; keeping the current checkout."
                fi
            elif git merge-base --is-ancestor "$UPSTREAM" HEAD; then
                step "GitHub check complete: this checkout is ahead of GitHub; keeping local commits."
            else
                step "GitHub and this checkout have diverged; keeping both untouched and skipping the pull."
            fi
        else
            step "Fetched GitHub, but this branch has no configured upstream; skipping automatic pull."
        fi
    else
        step "GitHub check failed; continuing with the current project version."
    fi
else
    step "No GitHub remote is configured; continuing with the current project version."
fi

fingerprint() {
    {
        git rev-parse HEAD
        git diff --binary HEAD --
        while IFS= read -r -d '' path; do
            [[ "$path" == "launch.sh" ]] && continue
            printf '%s\0' "$path"
            sha256sum -- "$path"
        done < <(git ls-files --others --exclude-standard -z)
    } | sha256sum | cut -d ' ' -f 1
}

CURRENT_FINGERPRINT="$(fingerprint)"
if [[ ! -x "$BINARY" || "$UPDATED" -eq 1 || ! -f "$STAMP" || "$(cat "$STAMP" 2>/dev/null || true)" != "$CURRENT_FINGERPRINT" ]]; then
    step "Compiling the release build..."
    cargo build --release
    [[ -x "$BINARY" ]] || fail "Build finished but $BINARY was not created"
    printf '%s\n' "$(fingerprint)" > "$STAMP"
    step "Release build complete."
else
    step "Release build is current; skipping compilation."
fi

if ! cmp -s "$BINARY" "$INSTALL_NAME" 2>/dev/null; then
    if [[ -w /usr/local/bin ]]; then
        install -m 755 "$BINARY" "$INSTALL_NAME.tmp"
        mv -f -- "$INSTALL_NAME.tmp" "$INSTALL_NAME"
    elif command -v sudo >/dev/null 2>&1 && sudo -v; then
        sudo install -m 755 "$BINARY" "$INSTALL_NAME.tmp"
        sudo mv -f -- "$INSTALL_NAME.tmp" "$INSTALL_NAME"
    else
        fail "Cannot install to /usr/local/bin. Run this script with sudo access."
    fi
    step "Installed the release binary at /usr/local/bin/$APP_NAME."
else
    step "The current release binary is already at /usr/local/bin/$APP_NAME."
fi

step "Starting $APP_NAME."
cd "$PROJECT_DIR"
exec "$INSTALL_NAME" "$@"
