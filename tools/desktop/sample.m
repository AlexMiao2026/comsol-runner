// Sample only the launched window and engine. GPU load belongs to the entire device.
#import <AppKit/AppKit.h>
#import <libproc.h>
#import <IOKit/IOKitLib.h>
#import <mach/mach_time.h>

static struct rusage_info_v6 usage(int pid) {
    struct rusage_info_v6 u = {0};
    if (proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&u)) {
        perror("proc_pid_rusage");
        exit(1);
    }
    return u;
}

static void report(const char *name, struct rusage_info_v6 a, struct rusage_info_v6 b, double elapsed) {
    mach_timebase_info_data_t scale;
    mach_timebase_info(&scale);
    double cpu = ((b.ri_user_time - a.ri_user_time) + (b.ri_system_time - a.ri_system_time))
        * (double)scale.numer / scale.denom / 1e9;
    printf("%s  CPU %.3f%% of one core  footprint %.2f MiB  energy %.3f mJ  disk %llu/%llu B  wakeups %llu\n",
        name, cpu * 100 / elapsed, (a.ri_phys_footprint + b.ri_phys_footprint) / 2097152.,
        (b.ri_energy_nj - a.ri_energy_nj) / 1e6, b.ri_diskio_bytesread - a.ri_diskio_bytesread,
        b.ri_diskio_byteswritten - a.ri_diskio_byteswritten, b.ri_interrupt_wkups - a.ri_interrupt_wkups);
}

static bool visible(int pid) {
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
    for (NSDictionary *w in windows) {
        if ([w[@"kCGWindowOwnerPID"] intValue] == pid && [w[@"kCGWindowLayer"] intValue] == 0 &&
            [w[@"kCGWindowBounds"][@"Width"] intValue] >= 900) return true;
    }
    return false;
}

static int deviceLoad(void) {
    io_service_t gpu = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOAccelerator"));
    if (!gpu) return -1;
    NSDictionary *stats = CFBridgingRelease(IORegistryEntryCreateCFProperty(
        gpu, CFSTR("PerformanceStatistics"), kCFAllocatorDefault, 0));
    IOObjectRelease(gpu);
    NSNumber *load = stats[@"Device Utilization %"];
    return load ? load.intValue : -1;
}

static void waitFor(double seconds) {
    [NSThread sleepForTimeInterval:seconds];
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc != 4) return 2;
        int ui = atoi(argv[1]), engine = atoi(argv[2]), seconds = atoi(argv[3]);
        waitFor(9);
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:ui];
        for (int hidden = 0; hidden <= 1; hidden++) {
            if (hidden) { [app hide]; waitFor(6); }
            if (visible(ui) == hidden) { fprintf(stderr, "Expected hidden=%d\n", hidden); return 1; }
            int before = deviceLoad();
            struct rusage_info_v6 u = usage(ui), e = usage(engine);
            double start = NSProcessInfo.processInfo.systemUptime;
            waitFor(seconds);
            struct rusage_info_v6 u1 = usage(ui), e1 = usage(engine);
            double elapsed = NSProcessInfo.processInfo.systemUptime - start;
            if (visible(ui) == hidden || elapsed < seconds - 0.1) return 1;
            printf("%s  %.3f s\n", hidden ? "Hidden" : "Visible", elapsed);
            printf("GPU device utilization at endpoints (all apps): %d, %d (-1 if missing)\n", before, deviceLoad());
            report("Window", u, u1, elapsed);
            report("Engine", e, e1, elapsed);
            fflush(stdout);
        }
    }
    return 0;
}
