package crqzycat.nyxmenu;

import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents;
import net.minecraft.client.gui.screens.TitleScreen;

/** Replaces the vanilla title screen with the Nyx one. No mixins, only the Fabric screen events. */
public class NyxMenuClient implements ClientModInitializer {
    @Override
    public void onInitializeClient() {
        ScreenEvents.AFTER_INIT.register((client, screen, scaledWidth, scaledHeight) -> {
            // exact class check: other mods' title screens (subclasses) are left alone
            if (screen.getClass() == TitleScreen.class) {
                client.execute(() -> client.gui.setScreen(new NyxTitleScreen()));
                // 26.2+ moved setScreen to Gui. If this does not compile on your version: client.setScreen(...)
            }
        });
    }
}
