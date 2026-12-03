# Descendant handoff

`bash::LaunchCleanup` is an opt-in launch owner. Existing `run` and
`run_with_handoff` calls still kill all descendants; no tool requests retention.
The owner must live until all its calls have returned and must be the launch's
only child-reaping owner. It changes the process-wide Linux subreaper setting,
restores that setting on drop, and kills and reaps adopted descendants on drop.
Do not nest owners or use it in a process with unrelated child processes.

`run_retaining_group` excludes the command's original host process group from
the per-call sweep. Detached sibling groups are still killed and reaped, without
a scan budget, depth limit or grace sleep. When the supervisor exits, the launch
subreaper adopts the retained processes. Output that must survive a call must
already be redirected away from its capture pipes. This primitive does not
implement promotion, journal files, stream persistence or budget accounting.

The launch writes terminal job status, including shutdown endings, before it
releases ownership. The forked supervisor cannot record terminal status: it runs
only async-signal-safe syscalls with stack storage, without allocation or opening
journal files. A future journal owner must collect exit status before the final
cleanup sweep; the sweep itself deliberately discards statuses.

Normal launch teardown kills and reaps retained descendants. Abrupt launch death
and sandboxed retention are not newly claimed by this prefactor: bubblewrap's
existing parent-death and namespace teardown rules remain unchanged. The new
real-process regression exercises explicit unsafe enforcement, while the existing
sandbox regressions continue to exercise unchanged call cleanup.
