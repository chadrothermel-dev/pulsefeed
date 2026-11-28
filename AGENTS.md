# PulseFeed Agent Instructions (CI/CD Workflow)

Whenever the user asks for an improvement, bug fix, or new feature in **PulseFeed**:

1. **Always use the GitHub Actions CI/CD pipeline (`.github/workflows/ci-cd.yml`) for deployment and release packaging** — do **not** manually SSH into the GCP VM to deploy or manually compile/upload Windows `.exe` / `.zip` / Android `.apk` files unless explicitly asked.
2. **Standard workflow for improvements:**
   - Implement the requested changes cleanly across backend (`backend/`), web UI (`frontend/`), and/or Android (`android/`) as applicable.
   - Run fast local verification (`npm run build` / `cargo check`) before pushing.
   - Update `CHANGELOG.md` (and `README.md` if user-facing behavior changed).
   - Commit and `git push origin main` — the CI/CD pipeline will automatically run Frontend, Backend, and Android CI checks, build & push `ghcr.io/chadrothermel-dev/pulsefeed:latest`, deploy to **`https://rss.maxwellshammer.com`** (`pulsefeed-vm` in GCP `us-east1-b`), and verify `/api/health`.
3. **Cutting a new downloadable release (Windows `.exe`, Portable `.zip`, Android `.apk`):**
   - Bump versions as needed, create the GitHub Release / push a `vX.Y.Z` tag (`git tag vX.Y.Z && git push origin vX.Y.Z`), and let GitHub Actions automatically compile and attach all Windows and Android release assets.
4. **Editions to preserve:**
   - **Personal Edition (`PULSEFEED_EDITION=personal`):** Local zero-login single-user mode (default for local Windows installer/launchers & standalone on-device Android).
   - **Enterprise Edition (`PULSEFEED_EDITION=enterprise`):** Hosted multi-user mode with RBAC, Team Boards, OAuth2 Identity Providers (Google, Microsoft Entra ID, Facebook), Webhooks, API Keys, and Audit Logs (default for Docker / GCP `https://rss.maxwellshammer.com`).
