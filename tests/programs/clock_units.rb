t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC, :nanosecond)
t1 = Process.clock_gettime(Process::CLOCK_MONOTONIC, :nanosecond)
p t1 - t0 >= 0
ms = Process.clock_gettime(Process::CLOCK_MONOTONIC, :millisecond)
s = Process.clock_gettime(Process::CLOCK_MONOTONIC, :second)
p (ms / 1000 - s).abs <= 1
f = Process.clock_gettime(Process::CLOCK_MONOTONIC, :float_second)
p (f - s).abs < 2.0
us = Process.clock_gettime(Process::CLOCK_REALTIME, :microsecond)
p us > 1_700_000_000_000_000
p (t1 - t0) / 1_000_000_000.0 < 1.0
