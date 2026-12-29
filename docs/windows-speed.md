# How fast Doorman is on Windows

Nobody has written this by hand. `trial report` makes it from the [saved results](windows-speed.jsonl), and fails if a target is missed. [The report on the trial](windows.md) says what the targets are for.

Measured with version [b485520](https://github.com/senavirathne/Doorman/commit/b485520f10e85e80cbff8759b127116805fafe72) in [this run](https://github.com/senavirathne/Doorman/actions/runs/52523561546), and for Windows 11 on Intel/AMD, version [b485520](https://github.com/senavirathne/Doorman/commit/b485520f10e85e80cbff8759b127116805fafe72) in [this one](https://github.com/senavirathne/Doorman/actions/runs/52523561571).

**All targets are met.**

All numbers are medians of the rounds. Answer times are those that 95 % of the answers stay below.

### 100 Mbit/s, 10 ms each way: Windows 11 Enterprise Evaluation (10.0.26300), AMD EPYC 9V74 80-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.2 Mbit/s | 95.7 Mbit/s | -0.6 % | above -5 % | met |
| Upload | 98.4 Mbit/s | 98.4 Mbit/s | +0.0 % | above -5 % | met |
| Download while an upload runs | 93.2 Mbit/s | 92.2 Mbit/s | -1.1 % | above -5 % | met |
| Upload while a download runs | 95.1 Mbit/s | 93.7 Mbit/s | -1.5 % | above -5 % | met |
| A game, idle line | 21.2 ms | 21.4 ms | +0.18 ms | below +2 ms | met |
| A game, busy processor | 21.2 ms | 21.4 ms | +0.17 ms | below +10 ms | met |
| A game during a download | 69.5 ms | 69.7 ms | +0.17 ms | below +10 ms | met |
| A game during an upload | 69.7 ms | 69.7 ms | -0.02 ms | below +10 ms | met |
| A game during both | 70.8 ms | 71.1 ms | +0.31 ms | below +10 ms | met |
| A video call during both | 72.2 ms | 71.2 ms | -0.98 ms | below +10 ms | met |
| Opening a connection | 21.7 ms | 3.2 ms | -18.44 ms |  |  |
| First answer of a new connection | 44.0 ms | 48.0 ms | +3.96 ms |  |  |
| A page with 50 connections | 115.2 ms | 182.3 ms | +67.13 ms |  |  |
| Longest standstill of a transfer | 463 ms | 410 ms | | | |
| Lost packets of 24000, full line | 17 | 9 | -0.033 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 3 times each second. During the measurements, it takes 4.0 % of the whole processor, which is 14.6 s of one core for a gigabyte. It needs at most 36 MB of memory.

### 100 Mbit/s, 10 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.3 Mbit/s | 95.7 Mbit/s | -0.5 % | above -5 % | met |
| Upload | 98.4 Mbit/s | 99.7 Mbit/s | +1.3 % | above -5 % | met |
| Download while an upload runs | 94.1 Mbit/s | 93.3 Mbit/s | -0.8 % | above -5 % | met |
| Upload while a download runs | 95.3 Mbit/s | 95.0 Mbit/s | -0.3 % | above -5 % | met |
| A game, idle line | 21.3 ms | 21.6 ms | +0.35 ms | below +2 ms | met |
| A game, busy processor | 20.9 ms | 21.0 ms | +0.09 ms | below +10 ms | met |
| A game during a download | 69.3 ms | 69.4 ms | +0.13 ms | below +10 ms | met |
| A game during an upload | 69.3 ms | 69.6 ms | +0.28 ms | below +10 ms | met |
| A game during both | 73.8 ms | 72.1 ms | -1.75 ms | below +10 ms | met |
| A video call during both | 75.2 ms | 70.8 ms | -4.41 ms | below +10 ms | met |
| Opening a connection | 21.4 ms | 1.2 ms | -20.13 ms |  |  |
| First answer of a new connection | 42.5 ms | 44.2 ms | +1.65 ms |  |  |
| A page with 50 connections | 47.5 ms | 62.9 ms | +15.42 ms |  |  |
| Longest standstill of a transfer | 272 ms | 273 ms | | | |
| Lost packets of 24000, full line | 8 | 7 | -0.004 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 3.4 % of the whole processor, which is 12.0 s of one core for a gigabyte. It needs at most 39 MB of memory.

### 300 Mbit/s, 5 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 200, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 290.0 Mbit/s | 289.1 Mbit/s | -0.3 % | above -5 % | met |
| Upload | 294.0 Mbit/s | 293.3 Mbit/s | -0.2 % | above -5 % | met |
| Download while an upload runs | 267.3 Mbit/s | 277.5 Mbit/s | +3.8 % | above -5 % | met |
| Upload while a download runs | 288.2 Mbit/s | 282.7 Mbit/s | -1.9 % | above -5 % | met |
| A game, idle line | 10.8 ms | 10.9 ms | +0.07 ms | below +2 ms | met |
| A game, busy processor | 11.0 ms | 11.1 ms | +0.07 ms | below +10 ms | met |
| A game during a download | 59.4 ms | 58.9 ms | -0.48 ms | below +10 ms | met |
| A game during an upload | 55.4 ms | 59.1 ms | +3.71 ms | below +10 ms | met |
| A game during both | 62.5 ms | 60.6 ms | -1.84 ms | below +10 ms | met |
| A video call during both | 60.9 ms | 63.8 ms | +2.87 ms | below +10 ms | met |
| Opening a connection | 10.9 ms | 0.9 ms | -9.98 ms |  |  |
| First answer of a new connection | 21.6 ms | 23.1 ms | +1.54 ms |  |  |
| A page with 50 connections | 24.7 ms | 33.1 ms | +8.40 ms |  |  |
| Longest standstill of a transfer | 146 ms | 163 ms | | | |
| Lost packets of 24000, full line | 0 | 0 | +0.000 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 4.9 % of the whole processor, which is 5.1 s of one core for a gigabyte. It needs at most 39 MB of memory.

### 1000 Mbit/s, 2 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 969.4 Mbit/s | 967.5 Mbit/s | -0.2 % | above -5 % | met |
| Upload | 970.6 Mbit/s | 969.0 Mbit/s | -0.2 % | above -5 % | met |
| A game, idle line | 5.1 ms | 5.3 ms | +0.13 ms | below +2 ms | met |
| A game, busy processor | 5.1 ms | 5.2 ms | +0.10 ms | below +10 ms | met |
| A game during a download | 48.8 ms | 53.9 ms | +5.15 ms | below +10 ms | met |
| A game during an upload | 53.2 ms | 53.7 ms | +0.50 ms | below +10 ms | met |
| Opening a connection | 5.4 ms | 1.7 ms | -3.74 ms |  |  |
| First answer of a new connection | 10.9 ms | 12.3 ms | +1.36 ms |  |  |
| A page with 50 connections | 17.1 ms | 36.4 ms | +19.30 ms |  |  |
| Longest standstill of a transfer | 80 ms | 104 ms | | | |
| Lost packets of 6000, full line | 0 | 1 | +0.017 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 7.6 % of the whole processor, which is 5.5 s of one core for a gigabyte. It needs at most 38 MB of memory.

### 100 Mbit/s, 60 ms each way: Windows 11 Enterprise (10.0.26200), Cobalt 100, 4 cores

4 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 84.5 Mbit/s | 83.6 Mbit/s | -1.1 % | above -5 % | met |
| Upload | 89.9 Mbit/s | 89.6 Mbit/s | -0.4 % | above -5 % | met |
| A game, idle line | 121.0 ms | 121.0 ms | +0.05 ms | below +2 ms | met |
| A game, busy processor | 121.0 ms | 121.0 ms | +0.06 ms | below +10 ms | met |
| A game during a download | 169.6 ms | 168.4 ms | -1.19 ms | below +10 ms | met |
| A game during an upload | 169.7 ms | 169.8 ms | +0.08 ms | below +10 ms | met |
| Opening a connection | 121.5 ms | 1.3 ms | -120.28 ms |  |  |
| First answer of a new connection | 242.9 ms | 244.2 ms | +1.27 ms |  |  |
| A page with 50 connections | 247.1 ms | 267.1 ms | +19.96 ms |  |  |
| Longest standstill of a transfer | 653 ms | 423 ms | | | |
| Lost packets of 4000, full line | 2 | 11 | +0.225 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 2 times each second. During the measurements, it takes 1.2 % of the whole processor, which is 21.3 s of one core for a gigabyte. It needs at most 38 MB of memory.

### 100 Mbit/s, 10 ms each way: Windows Server 2025 Datacenter (10.0.26100), Intel(R) Xeon(R) 6973P-C, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 96.3 Mbit/s | 95.8 Mbit/s | -0.5 % | above -5 % | met |
| Upload | 98.2 Mbit/s | 98.3 Mbit/s | +0.1 % | above -5 % | met |
| Download while an upload runs | 94.0 Mbit/s | 93.1 Mbit/s | -1.0 % | above -5 % | met |
| Upload while a download runs | 95.5 Mbit/s | 96.4 Mbit/s | +0.9 % | above -5 % | met |
| A game, idle line | 21.3 ms | 21.4 ms | +0.11 ms | below +2 ms | met |
| A game, busy processor | 21.2 ms | 21.3 ms | +0.09 ms | below +10 ms | met |
| A game during a download | 69.4 ms | 69.3 ms | -0.10 ms | below +10 ms | met |
| A game during an upload | 69.7 ms | 69.5 ms | -0.24 ms | below +10 ms | met |
| A game during both | 72.4 ms | 71.7 ms | -0.76 ms | below +10 ms | met |
| A video call during both | 73.2 ms | 71.0 ms | -2.20 ms | below +10 ms | met |
| Opening a connection | 21.7 ms | 1.4 ms | -20.30 ms |  |  |
| First answer of a new connection | 42.7 ms | 44.4 ms | +1.72 ms |  |  |
| A page with 50 connections | 46.5 ms | 59.3 ms | +12.79 ms |  |  |
| Longest standstill of a transfer | 283 ms | 455 ms | | | |
| Lost packets of 24000, full line | 22 | 14 | -0.033 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 2.5 % of the whole processor, which is 9.0 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 300 Mbit/s, 5 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 9V74 80-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 290.0 Mbit/s | 289.1 Mbit/s | -0.3 % | above -5 % | met |
| Upload | 293.1 Mbit/s | 293.3 Mbit/s | +0.1 % | above -5 % | met |
| Download while an upload runs | 273.9 Mbit/s | 279.2 Mbit/s | +1.9 % | above -5 % | met |
| Upload while a download runs | 287.9 Mbit/s | 286.2 Mbit/s | -0.6 % | above -5 % | met |
| A game, idle line | 11.2 ms | 11.2 ms | +0.09 ms | below +2 ms | met |
| A game, busy processor | 11.2 ms | 11.2 ms | +0.06 ms | below +10 ms | met |
| A game during a download | 58.9 ms | 59.2 ms | +0.30 ms | below +10 ms | met |
| A game during an upload | 59.0 ms | 56.3 ms | -2.62 ms | below +10 ms | met |
| A game during both | 63.6 ms | 63.1 ms | -0.51 ms | below +10 ms | met |
| A video call during both | 62.7 ms | 61.8 ms | -0.91 ms | below +10 ms | met |
| Opening a connection | 11.4 ms | 1.3 ms | -10.16 ms |  |  |
| First answer of a new connection | 22.5 ms | 23.8 ms | +1.37 ms |  |  |
| A page with 50 connections | 25.8 ms | 39.6 ms | +13.83 ms |  |  |
| Longest standstill of a transfer | 155 ms | 152 ms | | | |
| Lost packets of 24000, full line | 9 | 3 | -0.025 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 4.6 % of the whole processor, which is 4.8 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 1000 Mbit/s, 2 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 9V45 96-Core Processor, 4 cores

6 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 969.4 Mbit/s | 968.9 Mbit/s | -0.1 % | above -5 % | met |
| Upload | 971.1 Mbit/s | 970.9 Mbit/s | -0.0 % | above -5 % | met |
| A game, idle line | 5.1 ms | 5.2 ms | +0.06 ms | below +2 ms | met |
| A game, busy processor | 5.1 ms | 5.2 ms | +0.05 ms | below +10 ms | met |
| A game during a download | 49.6 ms | 53.3 ms | +3.70 ms | below +10 ms | met |
| A game during an upload | 53.3 ms | 53.1 ms | -0.21 ms | below +10 ms | met |
| Opening a connection | 5.3 ms | 1.6 ms | -3.72 ms |  |  |
| First answer of a new connection | 10.6 ms | 12.1 ms | +1.51 ms |  |  |
| A page with 50 connections | 12.6 ms | 19.9 ms | +7.29 ms |  |  |
| Longest standstill of a transfer | 101 ms | 102 ms | | | |
| Lost packets of 6000, full line | 0 | 2 | +0.033 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 3.6 % of the whole processor, which is 2.6 s of one core for a gigabyte. It needs at most 37 MB of memory.

### 100 Mbit/s, 60 ms each way: Windows Server 2025 Datacenter (10.0.26100), AMD EPYC 9V74 80-Core Processor, 4 cores

4 rounds.

| | Without | With Doorman | Difference | Target | |
|---|--:|--:|--:|--:|---|
| Download | 85.4 Mbit/s | 82.8 Mbit/s | -3.0 % | above -5 % | met |
| Upload | 90.5 Mbit/s | 90.8 Mbit/s | +0.4 % | above -5 % | met |
| A game, idle line | 121.1 ms | 121.2 ms | +0.11 ms | below +2 ms | met |
| A game, busy processor | 121.2 ms | 121.2 ms | +0.03 ms | below +10 ms | met |
| A game during a download | 169.1 ms | 167.5 ms | -1.62 ms | below +10 ms | met |
| A game during an upload | 169.5 ms | 169.1 ms | -0.34 ms | below +10 ms | met |
| Opening a connection | 121.5 ms | 1.2 ms | -120.22 ms |  |  |
| First answer of a new connection | 242.8 ms | 244.1 ms | +1.37 ms |  |  |
| A page with 50 connections | 247.1 ms | 258.2 ms | +11.09 ms |  |  |
| Longest standstill of a transfer | 653 ms | 501 ms | | | |
| Lost packets of 4000, full line | 12 | 11 | -0.025 % | below +0.05 %, if it is no chance | met |
| Processor, idle | | 0.00 % | | below 0.5 % | met |

Idle, Doorman wakes up the processor 1 times each second. During the measurements, it takes 0.9 % of the whole processor, which is 15.5 s of one core for a gigabyte. It needs at most 37 MB of memory.

