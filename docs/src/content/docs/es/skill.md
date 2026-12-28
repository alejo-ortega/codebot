---
title: Habilidad para agentes
---
Instala las instrucciones incluidas una vez por usuario:

```sh
codebot skill show
codebot skill install
codebot skill status
```

La ubicación predeterminada es `~/.agents/skills/codebot/SKILL.md`. Si tu cliente busca las habilidades en otro directorio, usa `codebot skill install --dir ~/.claude/skills`, por ejemplo. Usa el mismo `--dir` en los comandos posteriores. Mantén ese directorio fuera de los árboles de trabajo.

Vuelve a cargar tu agente y pregúntale dónde se implementa un comportamiento de Rust usando codebot. El binario debe estar en el `PATH` del agente y el servidor debe ser accesible para el usuario que lo ejecuta.

Después de actualizar el binario, ejecuta `codebot skill update`. Usa `codebot skill uninstall` para eliminar el archivo. Ninguno de los dos comandos sobrescribe cambios locales. Guarda una copia y mueve el archivo modificado antes de reinstalarlo.
