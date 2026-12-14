#!/usr/bin/env bash
set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
version=27.1.0
install_root=${CARGO_MUTANTS_INSTALL_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/oteryn/cargo-mutants/$version}
if [[ $install_root != /* ]]; then
    install_root=$PWD/$install_root
fi
mutants=$install_root/bin/cargo-mutants

export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0

if [[ ${1:-} != --help && ${1:-} != -h ]]; then
    if [[ ! -x $mutants || $("$mutants" mutants --version) != "cargo-mutants $version" ]]; then
        cargo install cargo-mutants --version "=$version" --locked --root "$install_root"
    fi
fi

cd -- "$script_dir/../../.."
exec python3 "$script_dir/qualify.py" "$mutants" "$version" "$@"
