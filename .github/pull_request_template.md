## Summary

What does this change and why?

## Related issue

Closes #

## Checklist

- [ ] `pnpm typecheck` passes
- [ ] `pnpm test` passes
- [ ] Rust: `cargo test --lib --manifest-path src-tauri/Cargo.toml` passes (if `src-tauri` changed)
- [ ] Python: `python -m pytest ml-sidecar eval -q` passes (if `ml-sidecar`/`eval` changed)
- [ ] Protocol bindings verified with `./protocol/gen.ps1 -Check` (if protocol changed)
- [ ] Documentation updated where behavior or setup changed

## Notes

Anything reviewers should know, including anything you could not test.
