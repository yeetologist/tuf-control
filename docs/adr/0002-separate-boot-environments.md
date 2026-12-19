# Separate observation, baseline, management and recovery

Installing a monitor must not change hardware, and returning to firmware behavior is not the same thing as recovering a failed experiment. Keep an ordinary generation available and use opt-in deployment modes with isolated state and explicit writer exclusions, rather than editing external configurations at startup. Recovery must work without loading the workload database.
