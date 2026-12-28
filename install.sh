#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
mkdir -p "$BIN_DIR"

cat > "${BIN_DIR}/open-zebra" <<EOF
#!/usr/bin/env bash
export PYTHONPATH="${REPO_DIR}\${PYTHONPATH:+:\$PYTHONPATH}"
exec python3 -m open_zebra "\$@"
EOF
chmod +x "${BIN_DIR}/open-zebra"

echo "Installed open-zebra CLI -> ${BIN_DIR}/open-zebra"
