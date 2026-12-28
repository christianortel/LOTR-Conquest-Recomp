// Prints decompiled C for the functions containing the given addresses.
//@category Recomp
import ghidra.app.decompiler.*;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.Function;

public class DecompileAt extends GhidraScript {
    @Override
    public void run() throws Exception {
        DecompInterface d = new DecompInterface();
        d.openProgram(currentProgram);
        for (String a : getScriptArgs()) {
            Function f = getFunctionContaining(toAddr(a));
            if (f == null) { println("no function at " + a); continue; }
            DecompileResults r = d.decompileFunction(f, 60, monitor);
            println("==== " + f.getEntryPoint() + " " + f.getName(true) + "\n"
                + (r.decompileCompleted() ? r.getDecompiledFunction().getC() : r.getErrorMessage()));
        }
    }
}
