# Xezim memory growth on intra-assignment repeat counts

The shared case `timing::blocking_intra_assignment_nonpositive_unknown_repeat`
checks the results and side effects of zero, negative and X/Z repeat counts.
IEEE 1800-2023 9.4.5 specifies when the assignment proceeds without waiting.
Celox executes the original case. On Linux, xezim 0.11.7 compiled the design,
then exceeded the 60 s simulation timeout in one run. In a second run its RSS
watchdog terminated the process at 36,301 MiB. Neither run reached `$finish`.

To recheck this case under a 1 GiB virtual-memory limit and three CPU seconds
per process, build the verifier first, then run the existing binary with the
limit inherited by xezim. From the repository root:

```sh
nix develop .#xezim --command cargo build --locked -p celox-test-suite \
  --features xezim --bin verify-sv-xezim
nix develop .#xezim --command sh -c 'ulimit -c 0
  exec prlimit --as=1073741824:1073741824 --cpu=3:3 -- \
    target/debug/verify-sv-xezim --include-ignored --fresh \
    --filter timing::blocking_intra_assignment_nonpositive_unknown_repeat'
```

Under that limit 0.11.7 reported a failed 150,994,944-byte allocation and
aborted. The exclusion applies only to this case on xezim.
