# Local-first setup (Ollama, LM Studio, MLX)

Fabr runs against any local server that speaks the OpenAI chat completions API. No cloud key is needed.

## 1. Start a local model

With Ollama:

```sh
brew install ollama
ollama serve                    # leave it running
ollama pull qwen2.5             # any model that supports tool calling
ollama pull nomic-embed-text    # only for the local memory tools
```

LM Studio: load a tool-calling model and start its server on port 1234. MLX: `mlx_lm.server --port 1234`.

## 2. Settings

The setup wizard writes these files. You can also write them by hand, which avoids the wizard's Telegram steps.

`~/.fabric-space/settings.toml`:

```toml
default_folder = "/Users/you/notes"
provider = "local"                                # or "anthropic"; local when left out
model = "qwen2.5"                                 # must match the name your server uses
local_base_url = "http://localhost:11434/v1"      # LM Studio and MLX: http://localhost:1234/v1

[setup]
completed_steps = ["folder", "model"]             # add "api_key" for anthropic
completed = true
```

`~/.fabric-space/secrets.toml`, mode 600, may be empty for a local model:

```toml
api_key = "..."              # optional, sent as a bearer token to local_base_url
anthropic_api_key = "..."    # only for provider = "anthropic", sent only to Anthropic
```

## 3. Run

```sh
cd app && npm ci && npm run tauri dev
```

1. Type a title on a folder and press Enter. Save writes a reminder to `<folder>/.fabric-space/tasks/`.
2. Press Generate with AI. The agent gathers context, defines the task, asks what is missing and plans.
3. Approve the plan. The tools then work inside the task's folder.
4. Before anything leaves the machine, such as an email, the run stops for a second approval of that exact action.
5. A second model call with a fresh context judges the result.

## Connectors

- **Granola** (read only): reads the local cache in `~/Library/Application Support/Granola`. `FABR_GRANOLA_PATH` points it elsewhere. Without a cache it returns nothing.
- **Local memory**: stores embeddings in `<folder>/.fabric-space/memory/` and `~/.fabric-space/memory/`. `FABR_EMBED_MODEL` changes the model. `FABR_LOCAL_BASE_URL` changes the server, here without `/v1`.
- **Learned preferences**: `~/.fabric-space/learned-preferences.json`, a local file.
- **Google Workspace**: see below.
- **Sponsor tools**: optional cloud services, see [SPONSOR_TRACKS.md](SPONSOR_TRACKS.md).
- **Skills**: `skill.md` files in `.fabric-space/skills/<name>/` of the folder, its parents or your home are added to the model's context. Example: `.fabric-space-example/skills/todos/skill.md`.

## Known gaps

- The wizard accepts a local model name without asking the server whether it exists.
- The wizard needs a Telegram bot to finish, although nothing uses it yet.
- Local memory calls Ollama's own `/api/embeddings`. With LM Studio or MLX you still need Ollama for memory.
- The local client was tested with fake servers. Two ignored tests, `live_openai_compat_smoke` and `live_anthropic_smoke`, call real ones.

## Google Workspace (Gmail/Calendar)

The Google Workspace connector adds four tools — `gmail_search`,
`gmail_read`, and `calendar_list` (read-only) plus `gmail_send` (outbound).
fabr performs **no interactive OAuth flow**: you mint a token once outside of
fabr and drop it on disk. With a `refresh_token` present, fabr auto-refreshes
the access token when it expires.

### One-time setup — mint a Google OAuth token (no interactive flow in fabr)

1. **Google Cloud project** — create (or pick) a project at
   <https://console.cloud.google.com>.
2. **Enable APIs** — in *APIs & Services > Library*, enable the **Gmail API**
   and the **Google Calendar API**.
3. **OAuth consent screen** — configure it (External or Internal). If the app
   is in *Testing*, add your account as a **test user**.
4. **OAuth client** — create an **OAuth 2.0 Client ID** of type **Desktop
   app**. Note the `client_id` and `client_secret`.
5. **Scopes** — grant these three when minting the token:
   - `https://www.googleapis.com/auth/gmail.readonly`
   - `https://www.googleapis.com/auth/gmail.send`
   - `https://www.googleapis.com/auth/calendar.readonly`
6. **Mint an access token** (pick one):
   - **(a) OAuth 2.0 Playground** — <https://developers.google.com/oauthplayground>:
     click the gear icon, check *"Use your own OAuth credentials"*, enter your
     client id/secret, select the three scopes, authorize, and exchange the
     code for tokens.
   - **(b) gcloud** —
     `gcloud auth application-default login --scopes=https://www.googleapis.com/auth/gmail.readonly,https://www.googleapis.com/auth/gmail.send,https://www.googleapis.com/auth/calendar.readonly`
     then read the token with
     `gcloud auth application-default print-access-token`.
7. **Provide the token to fabr** by EITHER:
   - set env `GOOGLE_OAUTH_TOKEN=<access_token>` (simplest, but access tokens
     expire in ~1h), OR
   - write a JSON file so fabr can auto-refresh (preferred, below).
8. **Preferred durable setup** — create `~/.fabric-space/google_token.json`
   containing:

   ```json
   {
     "access_token": "ya29....",
     "refresh_token": "1//...",
     "client_id": "<id>.apps.googleusercontent.com",
     "client_secret": "<secret>",
     "expiry": "2026-10-26T12:00:00Z"
   }
   ```

   With `refresh_token` + `client_id` + `client_secret` present, fabr performs
   a single refresh against <https://oauth2.googleapis.com/token> when the
   access token is expired and caches the new one back to the file.
9. **(Optional)** override the file location with env
   `GOOGLE_TOKEN_PATH=/custom/path/google_token.json` (default is
   `~/.fabric-space/google_token.json`).
10. **(If wiring availability via the sponsor key)** add
    `google_oauth_token = "<access_token>"` to `<fabric-space>/secrets.toml`,
    or set `GOOGLE_OAUTH_TOKEN`, so `configured()` / the planner view reports
    the four tools as enabled.

### Confirmation gate

`gmail_send` requires the `gmail.send` scope **and** passes the **M3 two-pass
final-confirm gate** before any mail leaves the machine. The three read tools
(`gmail_search`, `gmail_read`, `calendar_list`) only need their respective
`*.readonly` scopes and do not trigger the outbound-effect gate.
