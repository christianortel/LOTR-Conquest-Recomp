// Exports what the recompiler needs from an analysed program, as tab-separated text.
//@category Recomp
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
import java.nio.charset.StandardCharsets;

public class ExportForRecomp extends GhidraScript {
    private static String clean(String s) {
        return s.replaceAll("[\\t\\r\\n]", " ");
    }

    @Override
    public void run() throws Exception {
        File dir = new File(getScriptArgs()[0]);
        dir.mkdirs();
        FunctionManager fm = currentProgram.getFunctionManager();
        try (PrintWriter w = open(dir, "functions.tsv")) {
            for (Function f : fm.getFunctions(true)) {
                AddressSetView b = f.getBody();
                w.printf("%s\t%d\t%s\t%s\t%s\t%s%n", f.getEntryPoint(), b.getNumAddresses(),
                    f.isThunk() ? "thunk" : "-", f.hasNoReturn() ? "noreturn" : "-",
                    f.getSymbol().getSource(), clean(f.getName(true)));
            }
        }
        // Computed jump destinations: one line per (jump instruction, target).
        try (PrintWriter w = open(dir, "switches.tsv")) {
            for (Instruction i : currentProgram.getListing().getInstructions(true)) {
                if (!i.getFlowType().isJump() || !i.getFlowType().isComputed()) continue;
                for (Reference r : i.getReferencesFrom()) {
                    if (r.getReferenceType().isJump() && r.getToAddress().isMemoryAddress()) {
                        w.printf("%s\t%s%n", i.getAddress(), r.getToAddress());
                    }
                }
            }
        }
        try (PrintWriter w = open(dir, "strings.tsv")) {
            for (Data d : currentProgram.getListing().getDefinedData(true)) {
                if (d.hasStringValue() && d.getValue() != null) {
                    w.printf("%s\t%s%n", d.getAddress(), clean(d.getValue().toString()));
                }
            }
        }
        println("exported " + fm.getFunctionCount() + " functions to " + dir);
    }

    private PrintWriter open(File dir, String name) throws IOException {
        return new PrintWriter(new OutputStreamWriter(
            new BufferedOutputStream(new FileOutputStream(new File(dir, name))), StandardCharsets.UTF_8));
    }
}
