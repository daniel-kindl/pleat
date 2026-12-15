# Context

Terms used in Pleat. Source: [docs/spec.md](docs/spec.md), "Terminology".

- **kernel**: the headless editing engine; owns the authoritative text.
- **shell**: the GPUI desktop UI.
- **host**: plugin mediation and lifecycle.
- **plugin**: an independent binary (WASM core module or native library) that exposes capabilities.
- **distribution**: the core plus curated plugins and defaults.
- **renderer**: a presentation of the authoritative text.
- **capability**: a host operation that a plugin declares and configuration grants.
- **trusted native plugin**: in-process native code without sandbox guarantees.
- **safe mode**: startup without optional plugins.
- **quarantine**: automatic disabling of a plugin after repeated failures.
- **reference machine**: the benchmark host defined in the spec's benchmark protocol.
