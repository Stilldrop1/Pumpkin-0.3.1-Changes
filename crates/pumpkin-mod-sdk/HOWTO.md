# How to do it

Short answers for mods. `GUIDE.md` explains how a mod is made, and the examples `counter` and `press` are complete ones.

## Do something when a player breaks a block

Listen to the event in `declare`, and read it in `on_event`. An event tells what happened, so it is too late to stop it. `event::question` has what can still be stopped or changed.

## Keep a number after a restart

The memory of a mod is empty after a restart. Write the number with `save`, to the world, to a chunk, to a block entity or to an entity. The example `counter` does it for a world.

## Do something later

Plan a task with `tasks`. It still runs if the server restarts before. Do not count ticks in the memory of the mod.

## Change a block

Collect the changes with `Changes::new(world)` and send them once. They happen in the next tick, together. A block that is read directly after `send` is still the old one.

## Move things without losing any

Give all steps to one `stores::transfer`. Either all steps with `exact` happen, or nothing does. This is also how a machine pays: take the ingredients and add the result in the same call. Without room for the result, the ingredients stay.

## Make a machine with recipes

1. Give the block `stores` for what goes in and what comes out.
2. Write recipes of an own type, such as `"type": "press:pressing"`, into `data/press/recipe`.
3. Ask `server::match_recipes` which of them fits the items.
4. Do the exchange with one `stores::transfer`.

The example `press` is such a machine.

## Let the owner decide

Declare a setting. The owner finds it in `mods/settings`, and data files can depend on it with `pumpkin:load_if`.

## Work with another mod

Name it in `mod.toml` as `optional`, and call its functions with `mods`. The call fails with `Unsupported` or `InvalidTarget` if the other mod does not have the function, so go on without it.

# What an error means

A call that fails gives one of these. A function of a mod can return them too, and the log of the server then says which one it was.

| Error | What it means | What helps |
|---|---|---|
| `WrongScope` | The call is not possible here, such as asking for a block in `declare`. | Do it in `on_event`, `on_hook` or a task. |
| `Malformed` | The server could not read the request. | Look for wrong JSON, a name without its namespace, or a number that is not finite. Trying again does not help. |
| `Limit` | It was more than a mod can ask for at once. | Ask for less, or split it into several ticks. |
| `Fatal` | The call failed in a way that the mod can not go on from. | Do not return it for something that can be ignored, as the mod does not run again until the server restarts. |
| `Denied` | The mod does not have the permission, or another mod refused. | Name the permission in `mod.toml`. The owner has to allow it, in the console or in the configuration. |
| `InvalidTarget` | The world, entity, function or other thing is not there. | It can disappear at any time, so treat this as normal. |
| `Conflict` | Something else is using the target. | Ask again in the next tick. |
| `Unsupported` | This server does not know the operation. | Raise `host_api` in `mod.toml` to the version that has it. |
| `Unloaded` | The place is not loaded. | Wait until it is, or hold the area with the permission `pumpkin:hold_areas`. |

## The mod does not start

The server names the mod and the reason, and does not start without a required mod. The tool finds most mistakes earlier with `pumpkin-mod-tools check my_mod.zip`.

## The mod stopped

A mod that panics, takes too long or gives an answer that makes no sense is stopped until the server starts again. The log says why. Its blocks and items stay, but its code does not run.
# How to do it

Short answers for mods. `GUIDE.md` explains how a mod is made, and the examples `counter` and `press` are complete ones.

## Do something when a player breaks a block

Listen to the event in `declare`, and read it in `on_event`. An event tells what happened, so it is too late to stop it. `event::question` has what can still be stopped or changed.

## Keep a number after a restart

The memory of a mod is empty after a restart. Write the number with `save`, to the world, to a chunk, to a block entity or to an entity. The example `counter` does it for a world.

## Do something later

Plan a task with `tasks`. It still runs if the server restarts before. Do not count ticks in the memory of the mod.

## Change a block

Collect the changes with `Changes::new(world)` and send them once. They happen in the next tick, together. A block that is read directly after `send` is still the old one.

## Move things without losing any

Give all steps to one `stores::transfer`. Either all steps with `exact` happen, or nothing does. This is also how a machine pays: take the ingredients and add the result in the same call. Without room for the result, the ingredients stay.

## Make a machine with recipes

1. Give the block `stores` for what goes in and what comes out.
2. Write recipes of an own type, such as `"type": "press:pressing"`, into `data/press/recipe`.
3. Ask `server::match_recipes` which of them fits the items.
4. Do the exchange with one `stores::transfer`.

The example `press` is such a machine.

## Let the owner decide

Declare a setting. The owner finds it in `mods/settings`, and data files can depend on it with `pumpkin:load_if`.

## Work with another mod

Name it in `mod.toml` as `optional`, and call its functions with `mods`. The call fails with `Unsupported` or `InvalidTarget` if the other mod does not have the function, so go on without it.

# What an error means

A call that fails gives one of these. A function of a mod can return them too, and the log of the server then says which one it was.

| Error | What it means | What helps |
|---|---|---|
| `WrongScope` | The call is not possible here, such as asking for a block in `declare`. | Do it in `on_event`, `on_hook` or a task. |
| `Malformed` | The server could not read the request. | Look for wrong JSON, a name without its namespace, or a number that is not finite. Trying again does not help. |
| `Limit` | It was more than a mod can ask for at once. | Ask for less, or split it into several ticks. |
| `Fatal` | The call failed in a way that the mod can not go on from. | Do not return it for something that can be ignored, as the mod does not run again until the server restarts. |
| `Denied` | The mod does not have the permission, or another mod refused. | Name the permission in `mod.toml`. The owner has to allow it in the configuration. |
| `InvalidTarget` | The world, entity, function or other thing is not there. | It can disappear at any time, so treat this as normal. |
| `Conflict` | Something else is using the target. | Ask again in the next tick. |
| `Unsupported` | This server does not know the operation. | Raise `host_api` in `mod.toml` to the version that has it. |
| `Unloaded` | The place is not loaded. | Wait until it is, or hold the area with the permission `pumpkin:hold_areas`. |

## The mod does not start

The server names the mod and the reason, and does not start without a required mod. The tool finds most mistakes earlier with `pumpkin-mod-tools check my_mod.zip`.

## The mod stopped

A mod that panics, takes too long or gives an answer that makes no sense is stopped until the server starts again. The log says why. Its blocks and items stay, but its code does not run.
