import com.comsol.model.*;
import com.comsol.model.util.*;
import java.util.*;

/**
 * Standard cases: how much memory does COMSOL need on this computer for a model of a known size?
 * A steel part is clamped on one side and pulled at the other. Shape, study and mesh are chosen:
 *
 *   MemoryCases.class shape=cube study=sweep n=12 gpu=off
 *
 * shape: cube (compact, needs the most), plate (thin) or section (flat, 2D)
 * study: static, sweep (frequencies, with damping) or eigen (6 modes)
 * n:     elements along an edge of 1 m; steps: number of frequencies in a sweep
 */
public class MemoryCases {

  public static void main(String[] args) {
    Map<String, String> given = new LinkedHashMap<String, String>();
    given.put("shape", "cube");
    given.put("study", "static");
    given.put("n", "8");
    given.put("steps", "1");
    given.put("gpu", "off");
    for (int i = 0; args != null && i < args.length; i++) {
      String[] pair = args[i].split("=", 2);
      if (pair.length < 2 || !given.containsKey(pair[0])) {
        throw new IllegalArgumentException("Unknown parameter: " + args[i]);
      }
      given.put(pair[0], pair[1]);
    }
    System.out.println("[config] " + given);
    String study = given.get("study");
    int steps = study.equals("sweep") ? Integer.parseInt(given.get("steps")) : 1;
    System.out.println("[steps] " + steps);

    Model model = ModelUtil.create("Model");
    int dim = given.get("shape").equals("section") ? 2 : 3;
    build(model, given.get("shape"), dim, study.equals("sweep"));
    mesh(model, dim, given.get("n"));
    System.out.println("[elements] " + model.component("comp1").mesh("mesh1").getNumElem());

    model.study().create("std1");
    if (study.equals("sweep")) {
      double[] frequencies = new double[steps];
      for (int i = 0; i < steps; i++) {
        frequencies[i] = 100 + 50 * i;
      }
      model.study("std1").create("step1", "Frequency");
      model.study("std1").feature("step1").set("plist", frequencies);
    } else if (study.equals("eigen")) {
      model.study("std1").create("step1", "Eigenfrequency");
      model.study("std1").feature("step1").set("neigs", 6);
    } else {
      model.study("std1").create("step1", "Stationary");
    }
    model.study("std1").createAutoSequences("sol");
    if (given.get("gpu").equals("on")) useGpu(model.sol("sol1").feature());
    model.sol("sol1").runAll();
    System.out.println("[unknowns] " + model.sol("sol1").xmeshInfo().nDofs());

    // One number of the result, so that two computers and two solvers can be compared.
    model.result().numerical().create("max1", dim == 3 ? "MaxVolume" : "MaxSurface");
    model.result().numerical("max1").selection().all();
    model.result().numerical("max1").set("expr", new String[]{"solid.disp"});
    double[][] values = model.result().numerical("max1").getReal();
    System.out.println("[result] " + values[0][values[0].length - 1]);
    System.out.println("ALL DONE");
  }

  static void build(Model model, String shape, int dim, boolean damped) {
    model.component().create("comp1", true);
    model.component("comp1").geom().create("geom1", dim);
    model.component("comp1").geom("geom1").create("part", dim == 2 ? "Rectangle" : "Block");
    model.component("comp1").geom("geom1").feature("part")
        .set("size", dim == 2 ? new String[]{"1", "1"} : new String[]{"1", "1", shape.equals("plate") ? "0.02" : "1"});
    model.component("comp1").geom("geom1").run();
    side(model, "clamped", dim, "xmax", "0.001");
    side(model, "pulled", dim, "xmin", "0.999");

    model.component("comp1").material().create("steel", "Common");
    model.component("comp1").material("steel").propertyGroup("def").set("density", "7850");
    model.component("comp1").material("steel").propertyGroup("def").set("youngsmodulus", "2e11");
    model.component("comp1").material("steel").propertyGroup("def").set("poissonsratio", "0.3");

    model.component("comp1").physics().create("solid", "SolidMechanics", "geom1");
    if (damped) {
      // Damping makes the numbers complex, as in a real sweep. That doubles what the solver stores.
      model.component("comp1").physics("solid").feature("lemm1").create("dmp1", "Damping", dim);
      model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("DampingType", "IsotropicLossFactor");
      model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("eta_s_mat", "userdef");
      model.component("comp1").physics("solid").feature("lemm1").feature("dmp1").set("eta_s", "0.05");
    }
    model.component("comp1").physics("solid").create("fix1", "Fixed", dim - 1);
    model.component("comp1").physics("solid").feature("fix1").selection().named("clamped");
    model.component("comp1").physics("solid").create("load1", "BoundaryLoad", dim - 1);
    model.component("comp1").physics("solid").feature("load1").selection().named("pulled");
    model.component("comp1").physics("solid").feature("load1")
        .set("FperArea", dim == 2 ? new String[]{"0", "1e6", "0"} : new String[]{"0", "0", "1e6"});
  }

  static void side(Model model, String tag, int dim, String limit, String value) {
    model.component("comp1").selection().create(tag, "Box");
    model.component("comp1").selection(tag).set("entitydim", dim - 1);
    model.component("comp1").selection(tag).set(limit, value);
    model.component("comp1").selection(tag).set("condition", "inside");
  }

  static void mesh(Model model, int dim, String n) {
    model.component("comp1").mesh().create("mesh1");
    model.component("comp1").mesh("mesh1").create("free1", dim == 2 ? "FreeTri" : "FreeTet");
    model.component("comp1").mesh("mesh1").feature("size").set("custom", "on");
    model.component("comp1").mesh("mesh1").feature("size").set("hmax", "1/" + n);
    model.component("comp1").mesh("mesh1").feature("size").set("hmin", "0.5/" + n);
    model.component("comp1").mesh("mesh1").run();
  }

  /** Solve on the graphics card. The three settings belong together, see docs/agents/script.md. */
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
