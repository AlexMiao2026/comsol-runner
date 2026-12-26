using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]

namespace Runner
{
    // Optional cumulative board energy. A missing driver or counter is not a zero reading.
    public static class Energy
    {
        [DllImport("nvml.dll")] static extern int nvmlInit_v2();
        [DllImport("nvml.dll")] static extern int nvmlShutdown();
        [DllImport("nvml.dll")] static extern int nvmlDeviceGetCount_v2(out uint count);
        [DllImport("nvml.dll")] static extern int nvmlDeviceGetHandleByIndex_v2(uint index, out IntPtr gpu);
        [DllImport("nvml.dll")] static extern int nvmlDeviceGetTotalEnergyConsumption(IntPtr gpu, out ulong millijoules);

        public static Dictionary<string, double> Boards()
        {
            var readings = new Dictionary<string, double>();
            try
            {
                if (nvmlInit_v2() != 0) return readings;
                try
                {
                    uint count;
                    if (nvmlDeviceGetCount_v2(out count) != 0) return readings;
                    for (uint i = 0; i < count; i++)
                    {
                        IntPtr gpu;
                        ulong energy;
                        if (nvmlDeviceGetHandleByIndex_v2(i, out gpu) == 0 &&
                            nvmlDeviceGetTotalEnergyConsumption(gpu, out energy) == 0)
                            readings.Add("GPU" + i, energy / 1000.0);
                    }
                }
                finally { nvmlShutdown(); }
            }
            catch (DllNotFoundException) { }
            catch (EntryPointNotFoundException) { }
            return readings;
        }
    }
}
