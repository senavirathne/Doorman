# How fast Doorman is on Windows

Nobody has written this by hand. `trial report` makes it from the [saved results](windows-speed.jsonl), and fails if a target is missed. [The report on the trial](windows.md) says what the targets are for.

Measured with version [cc5d43a](https://github.com/senavirathne/Doorman/commit/cc5d43adc96af5c58d1079b6867e1a120e58eb30) in [this run](https://github.com/senavirathne/Doorman/actions/runs/52510649730), and for Windows 11 on Intel/AMD, version [7da5d5c](https://github.com/senavirathne/Doorman/commit/7da5d5c2f29a744f34fd7a08d52d1989ee381627) in [this one](https://github.com/senavirathne/Doorman/actions/runs/52510473091).

**All targets are met.**

All numbers are medians of the rounds. Answer times are those that 95 % of the answers stay below.

### 100 Mbit/s, 10 ms each way: Windows 11 Enterprise Evaluation (10.0.26300), INTEL(R) XEON(R) PLATINUM 8573C, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.2 Mbit/s | 95.6 Mbit/s | -0.6 % | above -5 % | met |
| Upload | 98.1 Mbit/s | 98.4 Mbit/s | +0.3 % | above -5 % | met |
| Download while an upload runs | 94.0 Mbit/s | 93.1 Mbit/s | -1.0 % | above -5 % | met |
| Upload while a download runs | 95.0 Mbit/s | 94.5 Mbit/s | -0.4 % | above -5 % | met |
| A game, idle line | 22.0 ms | 23.3 ms | +1.32 ms | below +2 ms | met |
| A game, busy processor | 21.2 ms | 21.5 ms | +0.30 ms | below +10 ms | met |
| A game during a download | 69.4 ms | 69.8 ms | +0.35 ms | below +10 ms | met |
| A game during an upload | 69.6 ms | 69.3 ms | -0.26 ms | below +10 ms | met |
| A game during both | 72.8 ms | 70.8 ms | -2.00 ms | below +10 ms | met |
| A video call during both | 76.1 ms | 72.2 ms | -3.86 ms | below +10 ms | met |
| Opening a connection | 24.1 ms | 5.4 ms | -18.71 ms |  |  |
| First answer of a new connection | 47.9 ms | 53.2 ms | +5.29 ms |  |  |
| A page with 50 connections | 69.8 ms | 119.4 ms | +49.62 ms |  |  |
| Longest standstill of a transfer | 1317 ms | 449 ms | | | |
| Lost packets of 24030, full line | 10 | 11 | +0.004 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.01 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 2 times each second. During the measurements, it takes 4.3 % of the whole processor, which is 15.8 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 100 Mbit/s, 10 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.2 Mbit/s | 95.8 Mbit/s | -0.4 % | above -5 % | met |
| Upload | 97.9 Mbit/s | 98.7 Mbit/s | +0.8 % | above -5 % | met |
| Download while an upload runs | 92.2 Mbit/s | 91.0 Mbit/s | -1.3 % | above -5 % | met |
| Upload while a download runs | 95.4 Mbit/s | 93.6 Mbit/s | -2.0 % | above -5 % | met |
| A game, idle line | 21.1 ms | 21.1 ms | +0.02 ms | below +2 ms | met |
| A game, busy processor | 20.9 ms | 21.0 ms | +0.12 ms | below +10 ms | met |
| A game during a download | 69.3 ms | 69.4 ms | +0.09 ms | below +10 ms | met |
| A game during an upload | 69.1 ms | 69.7 ms | +0.60 ms | below +10 ms | met |
| A game during both | 71.7 ms | 70.7 ms | -1.04 ms | below +10 ms | met |
| A video call during both | 72.1 ms | 70.9 ms | -1.26 ms | below +10 ms | met |
| Opening a connection | 21.3 ms | 1.3 ms | -20.06 ms |  |  |
| First answer of a new connection | 42.4 ms | 44.0 ms | +1.56 ms |  |  |
| A page with 50 connections | 46.9 ms | 61.8 ms | +14.91 ms |  |  |
| Longest standstill of a transfer | 239 ms | 359 ms | | | |
| Lost packets of 24030, full line | 10 | 15 | +0.021 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 3.5 % of the whole processor, which is 12.2 s of one core for a gigabyte. It needs at most 39 MB of memory.

### 300 Mbit/s, 5 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 289.8 Mbit/s | 289.0 Mbit/s | -0.3 % | above -5 % | met |
| Upload | 293.2 Mbit/s | 295.6 Mbit/s | +0.8 % | above -5 % | met |
| Download while an upload runs | 271.1 Mbit/s | 284.1 Mbit/s | +4.8 % | above -5 % | met |
| Upload while a download runs | 285.1 Mbit/s | 283.5 Mbit/s | -0.5 % | above -5 % | met |
| A game, idle line | 10.7 ms | 10.9 ms | +0.18 ms | below +2 ms | met |
| A game, busy processor | 11.0 ms | 11.1 ms | +0.08 ms | below +10 ms | met |
| A game during a download | 59.4 ms | 58.9 ms | -0.53 ms | below +10 ms | met |
| A game during an upload | 58.9 ms | 59.2 ms | +0.30 ms | below +10 ms | met |
| A game during both | 63.5 ms | 61.8 ms | -1.74 ms | below +10 ms | met |
| A video call during both | 62.1 ms | 60.3 ms | -1.85 ms | below +10 ms | met |
| Opening a connection | 11.2 ms | 1.3 ms | -9.89 ms |  |  |
| First answer of a new connection | 22.1 ms | 23.6 ms | +1.49 ms |  |  |
| A page with 50 connections | 27.1 ms | 46.3 ms | +19.17 ms |  |  |
| Longest standstill of a transfer | 165 ms | 295 ms | | | |
| Lost packets of 24030, full line | 4 | 4 | +0.000 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 7.8 % of the whole processor, which is 8.2 s of one core for a gigabyte. It needs at most 39 MB of memory.

### 1000 Mbit/s, 2 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 969.8 Mbit/s | 967.4 Mbit/s | -0.2 % | above -5 % | met |
| Upload | 972.8 Mbit/s | 971.1 Mbit/s | -0.2 % | above -5 % | met |
| A game, idle line | 5.2 ms | 5.3 ms | +0.14 ms | below +2 ms | met |
| A game, busy processor | 5.1 ms | 5.2 ms | +0.14 ms | below +10 ms | met |
| A game during a download | 52.3 ms | 52.8 ms | +0.47 ms | below +10 ms | met |
| A game during an upload | 52.5 ms | 53.4 ms | +0.89 ms | below +10 ms | met |
| Opening a connection | 5.5 ms | 1.7 ms | -3.79 ms |  |  |
| First answer of a new connection | 11.0 ms | 12.6 ms | +1.54 ms |  |  |
| A page with 50 connections | 18.1 ms | 44.1 ms | +25.91 ms |  |  |
| Longest standstill of a transfer | 94 ms | 147 ms | | | |
| Lost packets of 6000, full line | 0 | 1 | +0.017 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 8.2 % of the whole processor, which is 6.0 s of one core for a gigabyte. It needs at most 38 MB of memory.

### 100 Mbit/s, 60 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 200, 4 cores

4 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 84.4 Mbit/s | 82.9 Mbit/s | -1.9 % | above -5 % | met |
| Upload | 89.9 Mbit/s | 89.8 Mbit/s | -0.1 % | above -5 % | met |
| A game, idle line | 121.0 ms | 121.1 ms | +0.03 ms | below +2 ms | met |
| A game, busy processor | 120.9 ms | 120.9 ms | +0.03 ms | below +10 ms | met |
| A game during a download | 169.1 ms | 168.9 ms | -0.21 ms | below +10 ms | met |
| A game during an upload | 169.6 ms | 169.6 ms | -0.09 ms | below +10 ms | met |
| Opening a connection | 121.3 ms | 0.9 ms | -120.32 ms |  |  |
| First answer of a new connection | 242.5 ms | 243.4 ms | +0.96 ms |  |  |
| A page with 50 connections | 244.7 ms | 254.7 ms | +10.02 ms |  |  |
| Longest standstill of a transfer | 771 ms | 421 ms | | | |
| Lost packets of 4000, full line | 1 | 3 | +0.050 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.01 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 2 times each second. During the measurements, it takes 0.6 % of the whole processor, which is 11.3 s of one core for a gigabyte. It needs at most 39 MB of memory.

### 100 Mbit/s, 10 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 7763 64-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.3 Mbit/s | 95.8 Mbit/s | -0.5 % | above -5 % | met |
| Upload | 98.3 Mbit/s | 98.6 Mbit/s | +0.3 % | above -5 % | met |
| Download while an upload runs | 93.9 Mbit/s | 91.4 Mbit/s | -2.7 % | above -5 % | met |
| Upload while a download runs | 96.0 Mbit/s | 93.2 Mbit/s | -3.0 % | above -5 % | met |
| A game, idle line | 21.1 ms | 21.1 ms | +0.08 ms | below +2 ms | met |
| A game, busy processor | 21.2 ms | 21.3 ms | +0.08 ms | below +10 ms | met |
| A game during a download | 69.4 ms | 69.2 ms | -0.24 ms | below +10 ms | met |
| A game during an upload | 69.0 ms | 69.2 ms | +0.20 ms | below +10 ms | met |
| A game during both | 78.2 ms | 70.0 ms | -8.11 ms | below +10 ms | met |
| A video call during both | 73.4 ms | 72.9 ms | -0.47 ms | below +10 ms | met |
| Opening a connection | 21.5 ms | 1.7 ms | -19.80 ms |  |  |
| First answer of a new connection | 42.5 ms | 44.4 ms | +1.88 ms |  |  |
| A page with 50 connections | 47.7 ms | 65.1 ms | +17.43 ms |  |  |
| Longest standstill of a transfer | 242 ms | 417 ms | | | |
| Lost packets of 24030, full line | 9 | 16 | +0.029 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 3.3 % of the whole processor, which is 12.0 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 300 Mbit/s, 5 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 7763 64-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 290.0 Mbit/s | 289.0 Mbit/s | -0.3 % | above -5 % | met |
| Upload | 292.2 Mbit/s | 294.1 Mbit/s | +0.6 % | above -5 % | met |
| Download while an upload runs | 278.6 Mbit/s | 282.5 Mbit/s | +1.4 % | above -5 % | met |
| Upload while a download runs | 286.4 Mbit/s | 282.8 Mbit/s | -1.2 % | above -5 % | met |
| A game, idle line | 11.2 ms | 11.3 ms | +0.10 ms | below +2 ms | met |
| A game, busy processor | 11.2 ms | 11.3 ms | +0.09 ms | below +10 ms | met |
| A game during a download | 58.6 ms | 59.1 ms | +0.53 ms | below +10 ms | met |
| A game during an upload | 54.5 ms | 56.6 ms | +2.07 ms | below +10 ms | met |
| A game during both | 62.2 ms | 62.8 ms | +0.60 ms | below +10 ms | met |
| A video call during both | 62.7 ms | 62.3 ms | -0.37 ms | below +10 ms | met |
| Opening a connection | 11.5 ms | 1.6 ms | -9.95 ms |  |  |
| First answer of a new connection | 22.5 ms | 24.4 ms | +1.85 ms |  |  |
| A page with 50 connections | 27.9 ms | 49.8 ms | +21.89 ms |  |  |
| Longest standstill of a transfer | 144 ms | 168 ms | | | |
| Lost packets of 24030, full line | 10 | 1 | -0.037 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 6.6 % of the whole processor, which is 7.1 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 1000 Mbit/s, 2 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 9V45 96-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 969.8 Mbit/s | 968.3 Mbit/s | -0.2 % | above -5 % | met |
| Upload | 970.8 Mbit/s | 969.8 Mbit/s | -0.1 % | above -5 % | met |
| A game, idle line | 5.2 ms | 5.3 ms | +0.13 ms | below +2 ms | met |
| A game, busy processor | 5.2 ms | 5.3 ms | +0.10 ms | below +10 ms | met |
| A game during a download | 51.8 ms | 52.4 ms | +0.62 ms | below +10 ms | met |
| A game during an upload | 53.1 ms | 53.2 ms | +0.10 ms | below +10 ms | met |
| Opening a connection | 5.4 ms | 2.1 ms | -3.32 ms |  |  |
| First answer of a new connection | 10.7 ms | 12.8 ms | +2.07 ms |  |  |
| A page with 50 connections | 13.1 ms | 22.0 ms | +8.90 ms |  |  |
| Longest standstill of a transfer | 94 ms | 117 ms | | | |
| Lost packets of 6000, full line | 0 | 0 | +0.000 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 3.9 % of the whole processor, which is 2.8 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 100 Mbit/s, 60 ms each way: Windows Server 2025 Datacenter (10.0.26100), Intel(R) Xeon(R) 6973P-C, 4 cores

4 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 84.5 Mbit/s | 82.5 Mbit/s | -2.3 % | above -5 % | met |
| Upload | 89.9 Mbit/s | 89.0 Mbit/s | -1.0 % | above -5 % | met |
| A game, idle line | 121.1 ms | 121.2 ms | +0.07 ms | below +2 ms | met |
| A game, busy processor | 121.1 ms | 121.2 ms | +0.08 ms | below +10 ms | met |
| A game during a download | 168.6 ms | 169.4 ms | +0.78 ms | below +10 ms | met |
| A game during an upload | 169.3 ms | 168.9 ms | -0.34 ms | below +10 ms | met |
| Opening a connection | 121.6 ms | 1.4 ms | -120.23 ms |  |  |
| First answer of a new connection | 242.9 ms | 244.4 ms | +1.49 ms |  |  |
| A page with 50 connections | 246.3 ms | 259.1 ms | +12.81 ms |  |  |
| Longest standstill of a transfer | 652 ms | 500 ms | | | |
| Lost packets of 4000, full line | 1 | 15 | +0.350 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 0.8 % of the whole processor, which is 14.8 s of one core for a gigabyte. It needs at most 37 MB of memory.

