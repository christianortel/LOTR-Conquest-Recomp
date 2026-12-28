// Writes the decompiled C of every function, grouped into one file per 64 KB
// of addresses. Arguments: output directory, number of threads.
//@category Recomp
import ghidra.app.decompiler.*;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.Function;
import java.io.PrintWriter;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.AtomicInteger;

public class DecompileAll extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        Path out = Paths.get(a[0]);
        Files.createDirectories(out);
        int threads = Integer.parseInt(a[1]);
        TreeMap<Long, List<Function>> groups = new TreeMap<>();
        for (Function f : currentProgram.getFunctionManager().getFunctions(true)) {
            groups.computeIfAbsent(f.getEntryPoint().getOffset() >> 16, k -> new ArrayList<>()).add(f);
        }
        AtomicInteger done = new AtomicInteger(), failed = new AtomicInteger();
        ExecutorService pool = Executors.newFixedThreadPool(threads);
        List<Future<?>> jobs = new ArrayList<>();
        for (Map.Entry<Long, List<Function>> g : groups.entrySet()) {
            jobs.add(pool.submit(() -> {
                DecompInterface d = new DecompInterface();
                d.openProgram(currentProgram);
                try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(out.resolve(String.format("%04x.c", g.getKey()))))) {
                    for (Function f : g.getValue()) {
                        DecompileResults r = d.decompileFunction(f, 60, monitor);
                        boolean ok = r.decompileCompleted();
                        w.println("//==== " + f.getEntryPoint() + " " + f.getName(true));
                        w.println(ok ? r.getDecompiledFunction().getC().strip() : "// failed: " + r.getErrorMessage());
                        (ok ? done : failed).incrementAndGet();
                    }
                } finally {
                    d.dispose();
                }
                return null;
            }));
        }
        for (Future<?> j : jobs) j.get();
        pool.shutdown();
        println("decompiled " + done + ", failed " + failed + ", files " + groups.size());
    }
}
