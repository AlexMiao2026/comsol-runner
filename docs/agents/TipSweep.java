import com.comsol.model.*;
import com.comsol.model.util.*;
import java.util.*;

//RUN kind sweep
//RUN out  tip.csv field.png
//RUN gpu  ok

/** A plastic cantilever, shaken at its root: how much does the tip move at each frequency? */
public class TipSweep {

  public static void main(String[] args) {
    // 1. Parameters: defaults here, changed by "name=value" on the command line.
    Map<String, String> p = new LinkedHashMap<String, String>();
    p.put("length", "60[mm]");
    p.put("hmax", "3[mm]");
    p.put("gpu", "off");
    // COMSOL passes null instead of an empty list when there are none.
    for (int i = 0; args != null && i < args.length; i++) {
      String[] pair = args[i].split("=", 2);
      if (pair.length < 2 || !p.containsKey(pair[0])) {
        throw new IllegalArgumentException("Unknown parameter: " + args[i]);
      }
      p.put(pair[0], pair[1]);
    }
    System.out.println("[config] " + p);

    // 2. Model.
    Model model = ModelUtil.create("Model");
    model.param().set("length", p.get("length"));
    model.param().set("hmax", p.get("hmax"));
    model.component().create("comp1", true);
    model.component("comp1").geom().create("geom1", 3);
    model.component("comp1").geom("geom1").lengthUnit("mm");
    model.component("comp1").geom("geom1").create("bar", "Block");
    model.component("comp1").geom("geom1").feature("bar").set("size", new String[]{"length", "10", "2"});
    model.component("comp1").geom("geom1").run();
    box(model, "root", 2, "xmax", "0.01[mm]");
    box(model, "tip", 0, "xmin", "length-0.01[mm]");

    model.component("comp1").material().create("mat1", "Common");
    model.component("comp1").material("mat1").propertyGroup("def").set("density", "1200[kg/m^3]");
    model.component("comp1").material("mat1").propertyGroup("def").set("youngsmodulus", "2[GPa]");
    model.component("comp1").material("mat1").propertyGroup("def").set("poissonsratio", "0.35");

    model.component("comp1").physics().create("solid", "SolidMechanics", "geom1");
    model.component("comp1").physics("solid").feature("lemm1").create("dmp1", "Damping", 3);
    model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("DampingType", "IsotropicLossFactor");
    model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("eta_s_mat", "userdef");
    model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("eta_s", "0.05");
    model.component("comp1").physics("solid").create("shake", "Displacement2", 2);
    model.component("comp1").physics("solid").feature("shake").selection().named("root");
    model.component("comp1").physics("solid").feature("shake").set("Direction", new int[]{1, 1, 1});
    model.component("comp1").physics("solid").feature("shake").set("U0", new String[]{"0", "0", "0.01[mm]"});

    model.component("comp1").mesh().create("mesh1");
    model.component("comp1").mesh("mesh1").create("ftet1", "FreeTet");
    model.component("comp1").mesh("mesh1").feature("size").set("custom", "on");
    model.component("comp1").mesh("mesh1").feature("size").set("hmax", "hmax");
    model.component("comp1").mesh("mesh1").run();
    System.out.println("[elements] " + model.component("comp1").mesh("mesh1").getNumElem());

    // 3. Solve. The runner counts finished frequencies against this number.
    double[] frequencies = {50, 100, 150, 200, 250, 300, 350, 400};
    System.out.println("[steps] " + frequencies.length);
    model.study().create("std1");
    model.study("std1").create("freq", "Frequency");
    model.study("std1").feature("freq").set("plist", frequencies);
    model.study("std1").createAutoSequences("sol");
    if (p.get("gpu").equals("on")) {
      useGpu(model.sol("sol1").feature());
    }
    model.sol("sol1").runAll();

    // 4. Results: a table and a picture, both written by COMSOL into the job's folder.
    //    Every file name starts with "./": without it COMSOL 6.4 cannot write pictures.
    model.result().table().create("tbl1", "Table");
    model.result().numerical().create("tip1", "EvalPoint");
    model.result().numerical("tip1").selection().named("tip");
    model.result().numerical("tip1").set("expr", new String[]{"abs(w)"});
    model.result().numerical("tip1").set("table", "tbl1");
    model.result().numerical("tip1").setResult();
    model.result().table("tbl1").save("./tip.csv");

    model.result().create("pg1", "PlotGroup3D");
    model.result("pg1").create("surf1", "Surface");
    model.result("pg1").feature("surf1").set("expr", "abs(w)");
    model.result("pg1").run();
    model.result().export().create("img1", "Image");
    model.result().export("img1").set("sourceobject", "pg1");
    model.result().export("img1").set("size", "manualweb");
    model.result().export("img1").set("width", 1200);
    model.result().export("img1").set("height", 800);
    model.result().export("img1").set("pngfilename", "./field.png");
    model.result().export("img1").run();

    // 5. The last line: without it the job counts as failed. COMSOL then saves the solved model,
    //    and the runner keeps it only when somebody has asked for it, for example with --keep-model.
    System.out.println("ALL DONE");
  }

  static void box(Model model, String tag, int dimension, String side, String value) {
    model.component("comp1").selection().create(tag, "Box");
    model.component("comp1").selection(tag).set("entitydim", dimension);
    model.component("comp1").selection(tag).set(side, value);
    model.component("comp1").selection(tag).set("condition", "inside");
  }

  /** Sets the GPU solver on every direct solver, also on nested ones. */
  static void useGpu(SolverFeatureList features) {
    String[] tags = features.tags();
    for (int i = 0; i < tags.length; i++) {
      SolverFeature feature = features.get(tags[i]);
      if ("Direct".equals(feature.getType())) {
        feature.set("linsolver", "cudss");
        feature.set("cudssprecision", "double");
        feature.set("cudsshybridmemory", "never");
      }
      useGpu(feature.feature());
    }
  }
}
