# 112. A test double can intercept the wrong calls

**Lesson:** When a test double intercepts calls to fixture files, match
the fixture's own paths rather than a shape that real files can share.
Run the suite with CI's explicit artifacts as well as its defaults.
After production changes a routed call's path or arguments, repeat the
mutation check: the assertion can still pass after the double stops
recording the call. See the perturbation procedure in
[`testing.md`](../../development/testing.md).

An overly broad match can apply a fake's handling to a real artifact.
A stale match can let a call bypass the double and its recording logic.
The first defect may appear only with an artifact absent from local
validation. The second can leave a green test whose call log omits the
very operation its assertion claims to count.

**The preload intercepted CI's native analyzer** (#1776). The hook
fixture routed any `…/target/{debug,release}/bca` through Node so its
fake binaries could run on every OS. CI supplied the real checkout
binary through `BCA_TEST_BINARY`, and that path matched too. The hook's
`check` invocation tried to execute the native binary as JavaScript.
The historical suites passed 68 of 68 tests with the default PATH
analyzer, but only 65 of 68 with CI's explicit one. The preload now
names the fixture's two exact local-build paths.

**Resolving the executable path blinded the dedupe test** (#1776). A
production change made the hook probe PATH `bca` by its resolved file
path. The fixture still intercepted only the bare name `bca`. With
deduplication removed, the symlink's extra probe bypassed the fake's
recording logic, and all 71 tests passed under the mutation the test
claimed to catch. Routing the symlink's path made that mutation fail
exactly one test: the assertion that a local build also found on PATH
is probed once.
