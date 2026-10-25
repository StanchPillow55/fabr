# Sponsor credentials

Credentials were not re-probed on branch `sponsor-wiring`. This file does not say which keys are present or missing.

Secret values stay in the trusted backend (`<fabric-space>/secrets.toml` or the process environment). The planner receives tool names, input schemas, and enabled/disabled. Key values, tokens, and secret paths are not put in the plan prompt, the approval digest, the task log, or research notes.

Loaders know these names: `moss_project_id`, `moss_project_key`, `fo_api_key`, `cartesia_api_key`, `apify_api_token`, `brightdata_api_token`, `nessie_api_key`, `visa_cert_path`, `visa_key_path`. A missing Bright Data token disables only the Bright Data tools. Visa is skipped. Fo, Moss upload, Apify, Cartesia, and Nessie are not executable in this port.
