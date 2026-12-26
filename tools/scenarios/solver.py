"""Real models for the dual-host phase. Keep faults that require fake readings in replay."""
import json
from pathlib import Path

from check_local import compare, table
from .catalog import ROOT
from .node import digest, require

# Keep the timing of a network fault independent of how fast a small mesh solves.
# The script has already solved the model when it reaches this barrier.
BARRIER = """
    try {
      java.nio.file.Path home = java.nio.file.Paths.get(HOME_LITERAL);
      try (java.nio.file.WatchService watch = home.getFileSystem().newWatchService()) {
        home.register(watch, java.nio.file.StandardWatchEventKinds.ENTRY_CREATE);
        java.nio.file.Files.createTempFile(home, "entered-TAG-", ".gate");
        long end = System.nanoTime() + java.util.concurrent.TimeUnit.MINUTES.toNanos(40);
        while (!java.nio.file.Files.exists(home.resolve("release-TAG"))) {
          long left = end - System.nanoTime();
          if (left <= 0) throw new IllegalStateException("Release timed out");
          java.nio.file.WatchKey change = watch.poll(left, java.util.concurrent.TimeUnit.NANOSECONDS);
          if (change != null) {
            change.pollEvents();
            if (!change.reset()) throw new IllegalStateException("Gate closed");
          }
        }
      }
    } catch (Exception e) {
      throw new IllegalStateException(e);
    }
"""

BLOCKS = """
    try (java.io.PrintWriter file = new java.io.PrintWriter("./blocks.csv")) {
      for (int i = 1; i <= 100000; ++i) file.println(i + ",1.05e-5");
      if (file.checkError()) throw new IllegalStateException("Block export failed");
    } catch (java.io.IOException e) {
      throw new IllegalStateException(e);
    }
"""

LOADS = """
    model.result().numerical().create("max1", "MaxVolume");
    model.result().numerical("max1").selection().all();
    model.result().numerical("max1").set("expr", new String[]{"solid.disp"});
    try (java.io.PrintWriter file = new java.io.PrintWriter("./response.csv")) {
      file.println("% Load step, Displacement (m)");
      for (int i = 1; i <= 6; ++i) {
        double load = 1e6 * i / 6;
        model.component("comp1").physics("solid").feature("load1")
            .set("FperArea", new String[]{"0", "0", Double.toString(load)});
        model.sol("sol1").runAll();
        double[][] values = model.result().numerical("max1").getReal();
        file.println(i + "," + values[0][values[0].length - 1]);
      }
      if (file.checkError()) throw new IllegalStateException("Load export failed");
    } catch (java.io.IOException e) {
      throw new IllegalStateException(e);
    }
"""


def replace_one(text, old, new):
    require(text.count(old) == 1, f"Check the example script. Expected one {old!r}")
    return text.replace(old, new)


def prepare(lab, job):
    n = job.tag
    if n == 14:
        model = lab.q.saved("reference")
        return model, digest(lab.q.project / model)
    require(n <= 38, "Memory faults and forced stops are confined to replay")
    name = f"Case{n:02}"
    if n <= 10 or n == 15:
        text = (ROOT / "backend/engine/src/memory/MemoryCases.java").read_text("utf-8")
        text = text.replace("MemoryCases", name)
        study = {"load": "static", "eigen": "eigen", "sweep": "sweep"}[job.kind]
        text = replace_one(text, 'given.put("study", "static");', f'given.put("study", "{study}");')
        text = replace_one(text, 'given.put("n", "8");', f'given.put("n", "{5 + n % 5}");')
        text = replace_one(text, 'given.put("steps", "1");', f'given.put("steps", "{12 + n}");')
        if n == 15:
            text = replace_one(text, '"[steps] " + steps', '"[steps] 6"')
            start = text.index('    model.sol("sol1").runAll();')
            end = text.index('    System.out.println("ALL DONE");', start)
            text = text[:start] + LOADS + text[end:]
        else:
            text = replace_one(text, '    System.out.println("ALL DONE");', """
    model.result().table().create("tbl1", "Table");
    model.result().numerical("max1").set("table", "tbl1");
    model.result().numerical("max1").setResult();
    model.result().table("tbl1").save("./response.csv");
    System.out.println("ALL DONE");""")
        text = f"//RUN kind {job.kind}\n//RUN out response.csv\n" + text
    else:
        text = (ROOT / "docs/agents/TipSweep.java").read_text("utf-8").replace("TipSweep", name)
        if n == 19:
            text = replace_one(text, "//RUN kind sweep", "//RUN kind images")
            text = replace_one(text, "//RUN out  tip.csv field.png", "//RUN out field.png")
            text = replace_one(text, 'model.result().table("tbl1").save("./tip.csv");', "")
            text = replace_one(text, '"[steps] " + frequencies.length', '"[steps] 1"')
        elif n == 20:
            text = replace_one(text, "//RUN out  tip.csv field.png", "//RUN out tip.csv")
            text = replace_one(text, 'model.result().export("img1").run();', "")
        elif n == 27:
            text = "//RUN java-io\n//RUN out blocks.csv\n" + text
            text = replace_one(text, '    System.out.println("ALL DONE");', BLOCKS + '    System.out.println("ALL DONE");')
        elif n in (16, 22, 24):
            text = replace_one(text, 'p.put("hmax", "3[mm]");', 'p.put("hmax", "1[mm]");')
    if job.gate:
        home = lab.q.home if job.target == "q" else Path(lab.h.root).as_posix() + "/h"
        gate = BARRIER.replace("TAG", str(n)).replace("HOME_LITERAL", json.dumps(str(home)))
        text = "//RUN java-io\n" + replace_one(text, '    System.out.println("ALL DONE");',
                                                gate + '    System.out.println("ALL DONE");')
    file = name + ".java"
    return file, lab.nodes[job.source].put(file, text)


def numeric_checks(lab):
    def values(n):
        folder, = lab.rows("SELECT folder FROM submission WHERE id=?", lab.job(n)["submission_id"])
        return table(Path(folder["folder"]) / "results" / ("tbl1.csv" if n == 14 else "tip.csv"))

    reference = values(11)
    # Only the independently built CPU reference on the other host has the wider tolerance.
    compare(reference, values(12), "Case 12", rel_tol=1e-5)
    for n in (13, 14):
        compare(reference, values(n), f"Case {n}")
    require(lab.attempts(13)[0]["used_cudss"], "GPU run did not use cuDSS")
    lab.trace("Matched CPU, GPU, saved model and helper at all eight frequencies")
