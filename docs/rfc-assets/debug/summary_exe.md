### T1 (exe) CFI per configuration: user (dbg.c) functions only
| cc | arch | opt | CFI used | fns | fully covered | entry CFA=SP | call sites (RA-1) | CFA=FP at call sites | bytes CFA=FP | fns using FP-CFA | dwarf call sites |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gcc | x86_64 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 25 (100%) | 96% | 16 | 0 |
| gcc | x86_64 | O1 | eh_frame | 16 | 16 | 16/16 | 25 | 3 (12%) | 18% | 2 | 25 |
| gcc | x86_64 | O2 | eh_frame | 17 | 17 | 16/16 | 22 | 3 (14%) | 13% | 2 | 24 |
| gcc | x86_64 | O3 | eh_frame | 20 | 20 | 19/19 | 19 | 3 (16%) | 11% | 2 | 24 |
| gcc | x86_64 | Os | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 12% | 2 | 24 |
| gcc | i686 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 24 (96%) | 94% | 15 | 0 |
| gcc | i686 | O1 | eh_frame | 16 | 16 | 16/16 | 25 | 3 (12%) | 17% | 2 | 25 |
| gcc | i686 | O2 | eh_frame | 17 | 17 | 16/16 | 23 | 3 (13%) | 15% | 2 | 24 |
| gcc | i686 | O3 | eh_frame | 20 | 20 | 19/19 | 20 | 3 (15%) | 15% | 2 | 24 |
| gcc | i686 | Os | eh_frame | 16 | 16 | 16/16 | 23 | 22 (96%) | 88% | 15 | 24 |
| gcc | aarch64 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 3 (12%) | 20% | 2 | 0 |
| gcc | aarch64 | O1 | eh_frame | 16 | 16 | 16/16 | 25 | 3 (12%) | 15% | 2 | 25 |
| gcc | aarch64 | O2 | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 13% | 2 | 24 |
| gcc | aarch64 | O3 | eh_frame | 19 | 19 | 19/19 | 19 | 3 (16%) | 15% | 2 | 24 |
| gcc | aarch64 | Os | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 13% | 2 | 24 |
| gcc | armv7 | O0 | debug_frame | 16 | 16 | 16/16 | 26 | 26 (100%) | 91% | 16 | 0 |
| gcc | armv7 | O1 | debug_frame | 16 | 16 | 16/16 | 26 | 3 (12%) | 15% | 2 | 26 |
| gcc | armv7 | O2 | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 14% | 2 | 25 |
| gcc | armv7 | O3 | debug_frame | 19 | 19 | 19/19 | 20 | 3 (15%) | 11% | 2 | 25 |
| gcc | armv7 | Os | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 13% | 2 | 25 |
| clang | x86_64 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 25 (100%) | 96% | 16 | 0 |
| clang | x86_64 | O1 | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 17% | 2 | 22 |
| clang | x86_64 | O2 | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 23% | 2 | 22 |
| clang | x86_64 | O3 | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 22% | 2 | 22 |
| clang | x86_64 | Os | eh_frame | 16 | 16 | 16/16 | 22 | 3 (14%) | 17% | 2 | 22 |
| clang | i686 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 25 (100%) | 97% | 16 | 0 |
| clang | i686 | O1 | eh_frame | 16 | 16 | 16/16 | 24 | 3 (12%) | 15% | 2 | 24 |
| clang | i686 | O2 | eh_frame | 16 | 16 | 16/16 | 24 | 3 (12%) | 33% | 2 | 24 |
| clang | i686 | O3 | eh_frame | 16 | 16 | 16/16 | 24 | 3 (12%) | 32% | 2 | 24 |
| clang | i686 | Os | eh_frame | 16 | 16 | 16/16 | 24 | 3 (12%) | 15% | 2 | 24 |
| clang | aarch64 | O0 | eh_frame | 16 | 16 | 16/16 | 25 | 25 (100%) | 60% | 9 | 0 |
| clang | aarch64 | O1 | eh_frame | 16 | 16 | 16/16 | 22 | 22 (100%) | 54% | 7 | 22 |
| clang | aarch64 | O2 | eh_frame | 16 | 16 | 16/16 | 22 | 22 (100%) | 51% | 7 | 22 |
| clang | aarch64 | O3 | eh_frame | 16 | 16 | 16/16 | 22 | 22 (100%) | 51% | 7 | 22 |
| clang | aarch64 | Os | eh_frame | 16 | 16 | 16/16 | 22 | 22 (100%) | 56% | 7 | 22 |
| clang | armv7 | O0 | debug_frame | 16 | 16 | 16/16 | 26 | 26 (100%) | 95% | 16 | 0 |
| clang | armv7 | O1 | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 19% | 2 | 0 |
| clang | armv7 | O2 | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 14% | 2 | 0 |
| clang | armv7 | O3 | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 14% | 2 | 0 |
| clang | armv7 | Os | debug_frame | 16 | 16 | 16/16 | 23 | 3 (13%) | 19% | 2 | 0 |

### T1 (exe) RA / callee-saved rules at call sites (CFA-relative), distinct rule strings
- gcc x86_64 O0: {'r12:OFFSET:-24': 2, 'r16:OFFSET:-8': 25, 'r3:OFFSET:-24': 2, 'r3:OFFSET:-32': 2, 'r6:OFFSET:-16': 25}
- gcc x86_64 O2: {'r12:OFFSET:-16': 6, 'r16:OFFSET:-8': 22, 'r3:OFFSET:-32': 17, 'r6:OFFSET:-16': 3, 'r6:OFFSET:-24': 17}
- gcc i686 O0: {'r3:OFFSET:-12': 2, 'r3:OFFSET:-16': 2, 'r5:EXPRESSION:expr': 1, 'r5:OFFSET:-8': 24, 'r6:OFFSET:-12': 2, 'r8:OFFSET:-4': 25}
- gcc i686 O2: {'r3:OFFSET:-12': 1, 'r3:OFFSET:-16': 1, 'r3:OFFSET:-20': 18, 'r3:OFFSET:-8': 1, 'r5:EXPRESSION:expr': 1, 'r5:OFFSET:-8': 19, 'r6:OFFSET:-12': 1, 'r6:OFFSET:-16': 18, 'r7:OFFSET:-12': 18, 'r7:OFFSET:-8': 1, 'r8:OFFSET:-4': 23}
- gcc aarch64 O0: {'r19:OFFSET:-32': 2, 'r19:OFFSET:-64': 2, 'r20:OFFSET:-56': 2, 'r29:OFFSET:-128': 11, 'r29:OFFSET:-208': 1, 'r29:OFFSET:-32': 3, 'r29:OFFSET:-48': 3, 'r29:OFFSET:-80': 7, 'r30:OFFSET:-120': 11, 'r30:OFFSET:-200': 1, 'r30:OFFSET:-24': 3, 'r30:OFFSET:-40': 3, 'r30:OFFSET:-72': 7}
- gcc aarch64 O2: {'r19:OFFSET:-48': 1, 'r20:OFFSET:-40': 1, 'r21:OFFSET:-32': 1, 'r22:OFFSET:-24': 1, 'r23:OFFSET:-16': 1, 'r29:OFFSET:-16': 9, 'r29:OFFSET:-176': 1, 'r29:OFFSET:-64': 1, 'r29:OFFSET:-80': 11, 'r30:OFFSET:-168': 1, 'r30:OFFSET:-56': 1, 'r30:OFFSET:-72': 11, 'r30:OFFSET:-8': 9}
- gcc armv7 O0: {'r14:OFFSET:-4': 26, 'r4:OFFSET:-12': 2, 'r4:OFFSET:-24': 11, 'r4:OFFSET:-28': 2, 'r5:OFFSET:-20': 11, 'r5:OFFSET:-24': 2, 'r6:OFFSET:-20': 2, 'r7:OFFSET:-16': 13, 'r7:OFFSET:-8': 13, 'r8:OFFSET:-12': 13, 'r9:OFFSET:-8': 13}
- gcc armv7 O2: {'r10:OFFSET:-12': 5, 'r11:OFFSET:-8': 5, 'r14:OFFSET:-4': 23, 'r3:OFFSET:-40': 5, 'r3:OFFSET:-8': 2, 'r4:OFFSET:-16': 2, 'r4:OFFSET:-20': 11, 'r4:OFFSET:-24': 1, 'r4:OFFSET:-36': 5, 'r4:OFFSET:-8': 1, 'r5:OFFSET:-12': 2, 'r5:OFFSET:-16': 11, 'r5:OFFSET:-20': 1, 'r5:OFFSET:-32': 5, 'r6:OFFSET:-12': 11, 'r6:OFFSET:-16': 1, 'r6:OFFSET:-28': 5, 'r7:OFFSET:-12': 1, 'r7:OFFSET:-24': 5, 'r7:OFFSET:-8': 14, 'r8:OFFSET:-20': 5, 'r8:OFFSET:-8': 1, 'r9:OFFSET:-16': 5}
- clang x86_64 O0: {'r16:OFFSET:-8': 25, 'r6:OFFSET:-16': 25}
- clang x86_64 O2: {'r12:OFFSET:-48': 16, 'r13:OFFSET:-40': 16, 'r14:OFFSET:-16': 1, 'r14:OFFSET:-32': 18, 'r15:OFFSET:-24': 18, 'r16:OFFSET:-8': 22, 'r3:OFFSET:-16': 1, 'r3:OFFSET:-24': 1, 'r3:OFFSET:-40': 2, 'r3:OFFSET:-56': 16, 'r6:OFFSET:-16': 19}
- clang i686 O0: {'r3:OFFSET:-12': 25, 'r5:OFFSET:-8': 25, 'r6:OFFSET:-20': 11, 'r7:OFFSET:-16': 11, 'r8:OFFSET:-4': 25}
- clang i686 O2: {'r3:OFFSET:-12': 19, 'r3:OFFSET:-8': 5, 'r5:OFFSET:-8': 19, 'r6:OFFSET:-12': 1, 'r6:OFFSET:-16': 2, 'r6:OFFSET:-20': 18, 'r7:OFFSET:-12': 1, 'r7:OFFSET:-16': 18, 'r8:OFFSET:-4': 24}
- clang aarch64 O0: {'r29:OFFSET:-16': 25, 'r30:OFFSET:-8': 25}
- clang aarch64 O2: {'r19:OFFSET:-16': 1, 'r19:OFFSET:-8': 20, 'r20:OFFSET:-16': 20, 'r21:OFFSET:-24': 17, 'r22:OFFSET:-32': 17, 'r23:OFFSET:-40': 5, 'r24:OFFSET:-48': 5, 'r25:OFFSET:-64': 5, 'r28:OFFSET:-48': 1, 'r29:OFFSET:-16': 1, 'r29:OFFSET:-32': 4, 'r29:OFFSET:-48': 11, 'r29:OFFSET:-64': 1, 'r29:OFFSET:-80': 5, 'r30:OFFSET:-24': 4, 'r30:OFFSET:-40': 11, 'r30:OFFSET:-56': 1, 'r30:OFFSET:-72': 5, 'r30:OFFSET:-8': 1}
- clang armv7 O0: {'r14:OFFSET:-4': 26, 'r4:OFFSET:-16': 3, 'r6:OFFSET:-12': 3, 'r7:OFFSET:-8': 26}
- clang armv7 O2: {'r10:OFFSET:-12': 6, 'r11:OFFSET:-8': 6, 'r14:OFFSET:-4': 23, 'r4:OFFSET:-16': 13, 'r4:OFFSET:-28': 2, 'r4:OFFSET:-36': 6, 'r4:OFFSET:-8': 2, 'r5:OFFSET:-12': 12, 'r5:OFFSET:-24': 2, 'r5:OFFSET:-32': 6, 'r6:OFFSET:-12': 1, 'r6:OFFSET:-20': 2, 'r6:OFFSET:-28': 6, 'r6:OFFSET:-8': 11, 'r7:OFFSET:-16': 2, 'r7:OFFSET:-24': 6, 'r7:OFFSET:-8': 2, 'r8:OFFSET:-12': 2, 'r8:OFFSET:-20': 6, 'r9:OFFSET:-16': 6, 'r9:OFFSET:-8': 2}

### T2 (exe) variables in dbg.c subprograms (out-of-line; inlined copies listed separately)
| cc | arch | opt | frame_base | params | locals | inl vars | any location | single expr | loc list | no location | const_value | mean list coverage | reg | fbreg | breg | entry_value | implicit/stack_value | piece | addr |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| gcc | x86_64 | O0 | call_frame_cfax16 | 28 | 31 | 0 | 59/59 | 59 | 0 | 0 | 0 | - | 0 | 58 | 0 | 0 | 0 | 0 | 0 |
| gcc | x86_64 | O1 | call_frame_cfax16 | 28 | 32 | 0 | 60/60 | 13 | 47 | 0 | 0 | 0.73 | 48 | 6 | 1 | 24 | 20 | 2 | 0 |
| gcc | x86_64 | O2 | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 14 | 45 | 1 | 0 | 0.72 | 46 | 4 | 1 | 14 | 18 | 1 | 0 |
| gcc | x86_64 | O3 | call_frame_cfax19 | 35 | 39 | 0 | 67/74 | 20 | 47 | 4 | 3 | 0.69 | 53 | 5 | 1 | 15 | 20 | 1 | 0 |
| gcc | x86_64 | Os | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 15 | 44 | 1 | 0 | 0.76 | 50 | 4 | 1 | 13 | 17 | 1 | 0 |
| gcc | i686 | O0 | call_frame_cfax16 | 28 | 31 | 0 | 59/59 | 59 | 0 | 0 | 0 | - | 0 | 58 | 0 | 0 | 0 | 0 | 0 |
| gcc | i686 | O1 | call_frame_cfax16 | 28 | 32 | 0 | 58/60 | 24 | 34 | 2 | 0 | 0.62 | 25 | 35 | 2 | 0 | 18 | 2 | 0 |
| gcc | i686 | O2 | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 20 | 39 | 1 | 0 | 0.64 | 25 | 35 | 3 | 0 | 20 | 2 | 0 |
| gcc | i686 | O3 | call_frame_cfax19 | 35 | 39 | 0 | 70/74 | 24 | 46 | 1 | 3 | 0.67 | 32 | 36 | 2 | 1 | 27 | 2 | 0 |
| gcc | i686 | Os | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 21 | 38 | 1 | 0 | 0.67 | 25 | 37 | 11 | 0 | 18 | 2 | 0 |
| gcc | aarch64 | O0 | call_frame_cfax16 | 28 | 31 | 0 | 59/59 | 59 | 0 | 0 | 0 | - | 0 | 58 | 0 | 0 | 0 | 0 | 0 |
| gcc | aarch64 | O1 | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 8 | 51 | 1 | 0 | 0.78 | 48 | 4 | 1 | 28 | 20 | 1 | 0 |
| gcc | aarch64 | O2 | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 8 | 51 | 1 | 0 | 0.80 | 48 | 4 | 1 | 19 | 19 | 1 | 0 |
| gcc | aarch64 | O3 | call_frame_cfax19 | 35 | 39 | 0 | 68/74 | 12 | 56 | 3 | 3 | 0.79 | 52 | 5 | 1 | 19 | 22 | 1 | 0 |
| gcc | aarch64 | Os | call_frame_cfax16 | 28 | 32 | 0 | 59/60 | 10 | 49 | 1 | 0 | 0.80 | 51 | 4 | 1 | 15 | 17 | 1 | 0 |
| gcc | armv7 | O0 | call_frame_cfax16 | 28 | 31 | 0 | 59/59 | 59 | 0 | 0 | 0 | - | 0 | 58 | 0 | 0 | 0 | 0 | 0 |
| gcc | armv7 | O1 | call_frame_cfax16 | 28 | 32 | 0 | 58/60 | 10 | 48 | 2 | 0 | 0.80 | 43 | 7 | 1 | 19 | 15 | 5 | 0 |
| gcc | armv7 | O2 | call_frame_cfax16 | 28 | 32 | 0 | 58/60 | 9 | 49 | 2 | 0 | 0.80 | 42 | 7 | 2 | 18 | 15 | 5 | 0 |
| gcc | armv7 | O3 | call_frame_cfax19 | 35 | 39 | 0 | 69/74 | 13 | 56 | 2 | 3 | 0.81 | 47 | 9 | 2 | 19 | 23 | 6 | 0 |
| gcc | armv7 | Os | call_frame_cfax16 | 28 | 32 | 0 | 58/60 | 10 | 48 | 2 | 0 | 0.82 | 45 | 7 | 3 | 18 | 15 | 5 | 0 |
| clang | x86_64 | O0 | reg6x16 | 28 | 32 | 0 | 60/60 | 59 | 1 | 0 | 0 | 0.74 | 0 | 59 | 1 | 0 | 0 | 0 | 0 |
| clang | x86_64 | O1 | reg6x2,reg7x14 | 28 | 32 | 0 | 57/60 | 14 | 43 | 3 | 0 | 0.72 | 49 | 2 | 2 | 14 | 12 | 2 | 0 |
| clang | x86_64 | O2 | reg6x2,reg7x14 | 28 | 32 | 0 | 56/60 | 12 | 44 | 3 | 1 | 0.76 | 49 | 2 | 2 | 15 | 12 | 2 | 0 |
| clang | x86_64 | O3 | reg6x2,reg7x14 | 28 | 32 | 0 | 57/60 | 12 | 45 | 3 | 0 | 0.76 | 49 | 2 | 2 | 15 | 13 | 2 | 0 |
| clang | x86_64 | Os | reg6x2,reg7x14 | 28 | 32 | 0 | 56/60 | 13 | 43 | 3 | 1 | 0.72 | 48 | 2 | 2 | 14 | 12 | 2 | 0 |
| clang | i686 | O0 | reg5x16 | 28 | 32 | 0 | 60/60 | 59 | 1 | 0 | 0 | 0.73 | 0 | 59 | 1 | 0 | 0 | 0 | 0 |
| clang | i686 | O1 | call_frame_cfa consts plusx8,reg4x6,reg5x2 | 28 | 32 | 0 | 56/60 | 21 | 35 | 4 | 0 | 0.39 | 20 | 20 | 13 | 0 | 10 | 4 | 0 |
| clang | i686 | O2 | call_frame_cfa consts plusx9,reg4x5,reg5x2 | 28 | 32 | 0 | 55/60 | 19 | 36 | 4 | 1 | 0.48 | 19 | 19 | 16 | 0 | 10 | 4 | 0 |
| clang | i686 | O3 | call_frame_cfa consts plusx9,reg4x5,reg5x2 | 28 | 32 | 0 | 56/60 | 19 | 37 | 4 | 0 | 0.49 | 19 | 19 | 16 | 0 | 11 | 4 | 0 |
| clang | i686 | Os | call_frame_cfa consts plusx8,reg4x6,reg5x2 | 28 | 32 | 0 | 55/60 | 20 | 35 | 4 | 1 | 0.38 | 19 | 20 | 14 | 0 | 10 | 4 | 0 |
| clang | aarch64 | O0 | reg29x9,reg31x7 | 28 | 32 | 0 | 60/60 | 59 | 1 | 0 | 0 | 0.73 | 0 | 41 | 19 | 0 | 0 | 0 | 0 |
| clang | aarch64 | O1 | reg29x7,reg31x9 | 28 | 32 | 0 | 55/60 | 11 | 44 | 5 | 0 | 0.64 | 46 | 1 | 1 | 17 | 11 | 1 | 0 |
| clang | aarch64 | O2 | reg29x7,reg31x9 | 28 | 32 | 0 | 54/60 | 12 | 42 | 6 | 0 | 0.71 | 44 | 1 | 1 | 15 | 12 | 1 | 0 |
| clang | aarch64 | O3 | reg29x7,reg31x9 | 28 | 32 | 0 | 54/60 | 12 | 42 | 6 | 0 | 0.71 | 44 | 1 | 1 | 16 | 12 | 1 | 0 |
| clang | aarch64 | Os | reg29x7,reg31x9 | 28 | 32 | 0 | 54/60 | 10 | 44 | 5 | 1 | 0.63 | 45 | 1 | 1 | 16 | 11 | 1 | 0 |
| clang | armv7 | O0 | reg7x16 | 28 | 32 | 0 | 60/60 | 59 | 1 | 0 | 0 | 0.29 | 0 | 7 | 53 | 0 | 0 | 0 | 0 |
| clang | armv7 | O1 | reg13x14,reg7x2 | 28 | 32 | 0 | 56/60 | 10 | 46 | 4 | 0 | 0.65 | 44 | 3 | 0 | 16 | 10 | 4 | 0 |
| clang | armv7 | O2 | reg13x14,reg7x2 | 28 | 32 | 0 | 56/60 | 8 | 48 | 4 | 0 | 0.64 | 42 | 3 | 0 | 15 | 12 | 4 | 0 |
| clang | armv7 | O3 | reg13x14,reg7x2 | 28 | 32 | 0 | 56/60 | 8 | 48 | 4 | 0 | 0.65 | 42 | 3 | 0 | 15 | 12 | 4 | 0 |
| clang | armv7 | Os | reg13x14,reg7x2 | 28 | 32 | 0 | 56/60 | 9 | 47 | 4 | 0 | 0.65 | 44 | 3 | 0 | 15 | 10 | 4 | 0 |

### T3 (exe) prologue_end per user function
| cc | arch | opt | fns | 0 PE | 1 PE | >1 PE | PE at low_pc | PE == first other-line addr | PE offsets (bytes) |
|---|---|---|---:|---:|---:|---:|---:|---:|---|
| gcc | x86_64 | O0 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | x86_64 | O1 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | x86_64 | O2 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | x86_64 | O3 | 19 | 19 | 0 | 0 | 0 | 0 | [] |
| gcc | x86_64 | Os | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | i686 | O0 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | i686 | O1 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | i686 | O2 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | i686 | O3 | 19 | 19 | 0 | 0 | 0 | 0 | [] |
| gcc | i686 | Os | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | aarch64 | O0 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | aarch64 | O1 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | aarch64 | O2 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | aarch64 | O3 | 19 | 19 | 0 | 0 | 0 | 0 | [] |
| gcc | aarch64 | Os | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | armv7 | O0 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | armv7 | O1 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | armv7 | O2 | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| gcc | armv7 | O3 | 19 | 19 | 0 | 0 | 0 | 0 | [] |
| gcc | armv7 | Os | 16 | 16 | 0 | 0 | 0 | 0 | [] |
| clang | x86_64 | O0 | 16 | 0 | 16 | 0 | 0 | 11 | [7, 10, 11, 11, 11, 11, 11, 11, 12, 14, 14, 14, 15, 15, 20, 22] |
| clang | x86_64 | O1 | 16 | 0 | 16 | 0 | 8 | 6 | [0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 6, 7, 11, 12, 13, 16] |
| clang | x86_64 | O2 | 16 | 0 | 16 | 0 | 8 | 6 | [0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 6, 9, 11, 12, 13, 24] |
| clang | x86_64 | O3 | 16 | 0 | 16 | 0 | 8 | 6 | [0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 6, 9, 11, 11, 12, 13] |
| clang | x86_64 | Os | 16 | 0 | 16 | 0 | 7 | 7 | [0, 0, 0, 0, 0, 0, 0, 2, 3, 4, 6, 9, 11, 12, 13, 34] |
| clang | i686 | O0 | 16 | 0 | 16 | 0 | 0 | 12 | [9, 9, 12, 15, 18, 22, 25, 25, 25, 25, 28, 30, 31, 31, 32, 34] |
| clang | i686 | O1 | 16 | 0 | 16 | 0 | 0 | 12 | [4, 5, 6, 8, 9, 15, 16, 20, 20, 23, 24, 24, 24, 28, 32, 35] |
| clang | i686 | O2 | 16 | 0 | 16 | 0 | 0 | 12 | [4, 5, 7, 10, 13, 15, 16, 20, 20, 21, 23, 24, 24, 24, 28, 35] |
| clang | i686 | O3 | 16 | 0 | 16 | 0 | 0 | 12 | [4, 5, 10, 13, 15, 16, 20, 20, 21, 23, 24, 24, 24, 28, 28, 35] |
| clang | i686 | Os | 16 | 0 | 16 | 0 | 0 | 12 | [4, 5, 6, 8, 8, 9, 14, 16, 20, 20, 23, 24, 24, 24, 28, 35] |
| clang | aarch64 | O0 | 16 | 0 | 16 | 0 | 0 | 12 | [8, 12, 12, 12, 16, 16, 16, 16, 16, 16, 20, 20, 24, 24, 28, 72] |
| clang | aarch64 | O1 | 16 | 0 | 16 | 0 | 8 | 7 | [0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 8, 12, 16, 16, 24, 24] |
| clang | aarch64 | O2 | 16 | 0 | 16 | 0 | 9 | 6 | [0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 8, 12, 12, 16, 24, 28] |
| clang | aarch64 | O3 | 16 | 0 | 16 | 0 | 9 | 6 | [0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 8, 12, 12, 16, 24, 28] |
| clang | aarch64 | Os | 16 | 0 | 16 | 0 | 7 | 8 | [0, 0, 0, 0, 0, 0, 0, 4, 4, 8, 12, 12, 16, 16, 24, 40] |
| clang | armv7 | O0 | 16 | 0 | 16 | 0 | 0 | 12 | [8, 8, 8, 10, 10, 10, 10, 10, 10, 12, 14, 14, 14, 14, 18, 18] |
| clang | armv7 | O1 | 16 | 0 | 16 | 0 | 6 | 9 | [0, 0, 0, 0, 0, 0, 2, 4, 6, 6, 6, 6, 8, 10, 10, 12] |
| clang | armv7 | O2 | 16 | 0 | 16 | 0 | 6 | 9 | [0, 0, 0, 0, 0, 0, 2, 4, 4, 4, 4, 6, 6, 6, 8, 10] |
| clang | armv7 | O3 | 16 | 0 | 16 | 0 | 6 | 9 | [0, 0, 0, 0, 0, 0, 2, 4, 4, 4, 4, 6, 6, 6, 8, 10] |
| clang | armv7 | Os | 16 | 0 | 16 | 0 | 6 | 9 | [0, 0, 0, 0, 0, 0, 4, 4, 4, 4, 4, 6, 6, 6, 8, 10] |
