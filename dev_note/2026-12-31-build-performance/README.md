# Mac build time and generated bindings

The Mac build still asks Cargo to build the engine and the bridge and run the generator.
With the pinned UniFFI 0.33.0, the optional formatting step runs on both Swift files.
It sends the result to standard output and drops it. It does not change the generated files.
The generator now runs with `--no-format`. It still reads the full Cargo metadata.

~~~text
Rust library + binding.toml -> UniFFI -> two Swift files and two headers
                                    -> compare files -> Swift build -> sign and verify
~~~

## Measurements

The same isolated checkout, Release settings, one running job and window text were used
on both sides. The times include the Builder preview. Each cell shows the median and the
observed range in seconds. The first build after the change was a warm-up.

| Input | Before | After | Saved |
|---|---:|---:|---:|
| No change | 3.822 (3.647–4.302) | 3.161 (3.079–3.268) | 0.661 s, 17.3% |
| One Swift edit | 6.977 (6.813–7.725) | 6.426 (6.303–6.814) | 0.551 s, 7.9% |
| Reverse the edit | 7.117 (7.057–7.342) | 6.364 (6.222–6.445) | 0.753 s, 10.6% |

Each side has three measurements except the original edit, which has four. A reverse edit
overlapped another build. Its time was excluded. Repeating the edit and reversal supplied
one more valid measurement for each direction. The generator command on unchanged input
went from 1.295 to 0.733 seconds at the median. The second request for the engine took
0.087 seconds in the first warm run and did not call rustc again. The standalone entry
still builds that engine.

The original and changed builds produced the same SHA-256 values for both Swift files,
both headers and the module map. The app contained the expected marker after the edit
and its reversal. No solver, running installation or live queue was needed.

## When changing the bridge

Use [the project checks](../../docs/testing.md) first. With a new UniFFI version or a different
formatter, compare the generated files again and verify the native build before relying on
these results. A compiler, dependency or signing change calls for a separate comparison.
