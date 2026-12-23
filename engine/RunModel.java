import com.comsol.model.*;
import com.comsol.model.util.*;
import java.util.*;

/**
 * The runner's own script for a model file (.mph). It works in the job's folder.
 *
 *   RunModel.class plate.mph look              prints what the file contains, solves nothing
 *   RunModel.class plate.mph std1 gap=0.6[mm]  sets parameters, solves the study, writes all files
 *
 * The runner adds gpu=on or gpu=off when the model is set to the GPU solver.
 */
public class RunModel {

  public static void main(String[] args) throws Exception {
    Model model = ModelUtil.load("Model", "./" + args[0]);
    if (args[1].equals("look")) {
      look(model);
    } else {
      solve(model, args);
    }
  }

  /** What the engine must know before the job waits. */
  static void look(Model model) {
    String[] names = model.param().varnames();
    for (int i = 0; i < names.length; i++) {
      System.out.println("[parameter] " + names[i] + "=" + model.param().get(names[i]));
    }
    String[] studies = model.study().tags();
    for (int i = 0; i < studies.length; i++) {
      System.out.println("[study] " + studies[i] + " " + kind(model.study(studies[i])) + " " + steps(model.study(studies[i])));
    }
    Set<String> files = new LinkedHashSet<String>();
    for (Iterator<String> i = tables(model).iterator(); i.hasNext();) {
      files.add(i.next() + ".csv");
    }
    String[] exports = model.result().export().tags();
    for (int i = 0; i < exports.length; i++) {
      ExportFeature export = model.result().export(exports[i]);
      if (fileProperty(export) != null && !files.add(fileName(export))) {
        throw new IllegalStateException("Two exports of the model write " + fileName(export) + ". Give them different names.");
      }
    }
    for (Iterator<String> i = files.iterator(); i.hasNext();) {
      System.out.println("[file] " + i.next());
    }
    if (!onGpu(model).isEmpty()) System.out.println("[gpu] ok");
  }

  static void solve(Model model, String[] args) {
    List<String> known = Arrays.asList(model.param().varnames());
    List<String> given = new ArrayList<String>();
    for (int i = 2; i < args.length; i++) {
      String[] pair = args[i].split("=", 2);
      if (args[i].equals("gpu=off")) {
        useProcessor(model);
      } else if (!args[i].equals("gpu=on")) {
        if (pair.length < 2 || !known.contains(pair[0])) {
          throw new IllegalArgumentException("The model has no parameter " + pair[0] + ". It has " + known + ".");
        }
        model.param().set(pair[0], pair[1]);
      }
      given.add(args[i]);
    }
    Study study = model.study(args[1]);
    System.out.println("[config] " + given);
    System.out.println("[steps] " + steps(study));

    study.run();

    // The first evaluation into a table replaces the old rows, the others are added to it.
    List<String> filled = new ArrayList<String>();
    String[] evaluations = model.result().numerical().tags();
    for (int i = 0; i < evaluations.length; i++) {
      NumericalFeature evaluation = model.result().numerical(evaluations[i]);
      String table = evaluation.getString("table");
      if (!tables(model).contains(table)) continue;
      if (filled.contains(table)) {
        evaluation.appendResult();
      } else {
        evaluation.setResult();
        filled.add(table);
      }
    }
    for (int i = 0; i < filled.size(); i++) {
      model.result().table(filled.get(i)).save("./" + filled.get(i) + ".csv");
    }
    String[] groups = model.result().evaluationGroup().tags();
    for (int i = 0; i < groups.length; i++) {
      model.result().evaluationGroup(groups[i]).run();
      model.result().evaluationGroup(groups[i]).save("./" + groups[i] + ".csv");
    }

    // The model names folders of the project it comes from. Everything is written here instead.
    String[] exports = model.result().export().tags();
    for (int i = 0; i < exports.length; i++) {
      ExportFeature export = model.result().export(exports[i]);
      if (fileProperty(export) == null) continue;
      export.set(fileProperty(export), "./" + fileName(export));
      export.run();
    }
    System.out.println("ALL DONE");
  }

  /** The kind of job, in the runner's words. */
  static String kind(Study study) {
    String kind = "load";
    String[] tags = study.feature().tags();
    for (int i = 0; i < tags.length; i++) {
      String type = study.feature(tags[i]).getType();
      if (type.startsWith("Eigen")) return "eigen";
      if (type.startsWith("Frequency")) kind = "sweep";
    }
    return kind;
  }

  /** How many frequencies, or else solves, the log will show. COMSOL turns range(50,10,90) into numbers. */
  static int steps(Study study) {
    boolean sweep = kind(study).equals("sweep");
    int cases = 1;
    int each = 0;
    String[] tags = study.feature().tags();
    for (int i = 0; i < tags.length; i++) {
      StudyFeature step = study.feature(tags[i]);
      if (!step.isActive()) continue;
      if (step.getType().equals("Parametric")) {
        double[][] lists = step.getDoubleMatrix("plistarr");
        boolean all = step.getString("sweeptype").equals("filled");
        for (int k = 0; k < lists.length; k++) {
          if (all || k == 0) cases *= Math.max(1, lists[k].length);
        }
      } else if (!sweep) {
        each++;
      } else if (step.getType().startsWith("Frequency")) {
        each += step.getDoubleArray("plist").length;
      }
    }
    return cases * each;
  }

  /** Tables that an evaluation of this model fills, also those of evaluation groups. */
  static List<String> tables(Model model) {
    List<String> all = Arrays.asList(model.result().table().tags());
    List<String> used = new ArrayList<String>();
    String[] evaluations = model.result().numerical().tags();
    for (int i = 0; i < evaluations.length; i++) {
      String table = model.result().numerical(evaluations[i]).getString("table");
      if (all.contains(table) && !used.contains(table)) used.add(table);
    }
    used.addAll(Arrays.asList(model.result().evaluationGroup().tags()));
    return used;
  }

  /** The property with the file name depends on the kind of export and on its format. */
  static String fileProperty(ExportFeature export) {
    List<String> all = Arrays.asList(export.properties());
    if (all.contains("imagetype")) return export.getString("imagetype") + "filename";
    if (all.contains("movietype")) return export.getString("movietype") + "filename";
    return all.contains("filename") ? "filename" : null;
  }

  /** The name without its folder. An export without a name gets its tag, such as img1.png. */
  static String fileName(ExportFeature export) {
    String property = fileProperty(export);
    String path = export.getString(property);
    String name = path.substring(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1);
    if (name.length() > 0) return name;
    return export.tag() + "." + (property.equals("filename") ? "txt" : property.replace("filename", ""));
  }

  /** Direct solvers that are set to the GPU. */
  static List<SolverFeature> onGpu(Model model) {
    List<SolverFeature> found = new ArrayList<SolverFeature>();
    String[] tags = model.sol().tags();
    for (int i = 0; i < tags.length; i++) {
      collect(model.sol(tags[i]).feature(), found);
    }
    return found;
  }

  static void collect(SolverFeatureList features, List<SolverFeature> found) {
    String[] tags = features.tags();
    for (int i = 0; i < tags.length; i++) {
      SolverFeature feature = features.get(tags[i]);
      if ("Direct".equals(feature.getType()) && "cudss".equals(feature.getString("linsolver"))) found.add(feature);
      collect(feature.feature(), found);
    }
  }

  static void useProcessor(Model model) {
    for (Iterator<SolverFeature> i = onGpu(model).iterator(); i.hasNext();) {
      i.next().set("linsolver", "mumps");
    }
  }
}
