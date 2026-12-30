# Upgrades must not delete the version a running process is executing from:
# mise up would prune the old install dir out from under a live session.
mise settings set upgrade.auto_prune false

simba-mise-install codex
simba-mise-install claude
simba-mise-install gh
simba-mise-install opencode
simba-mise-install npm:playwright playwright
simba-mise-install github:can1357/oh-my-pi omp
simba-mise-install npm:@xai-official/grok grok
simba-mise-install npm:@kitlangton/ghui ghui
simba-mise-install aqua:modem-dev/hunk hunk
