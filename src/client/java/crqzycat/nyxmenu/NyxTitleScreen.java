package crqzycat.nyxmenu;

import java.util.Random;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.gui.screens.options.OptionsScreen;
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen;
import net.minecraft.network.chat.Component;

/** Night sky, big NYX logo and four buttons. Colours can be set by the launcher with -Dnyx.bg=#rrggbb -Dnyx.accent=#rrggbb. */
public class NyxTitleScreen extends Screen {
    private static final int BG = color("nyx.bg", 0x0D0B14);
    private static final int ACCENT = color("nyx.accent", 0x8B5CF6);

    private int[] starX = new int[0];
    private int[] starY = new int[0];
    private int[] starSize = new int[0];

    public NyxTitleScreen() {
        super(Component.literal("Nyx"));
    }

    private static int color(String property, int fallback) {
        String v = System.getProperty(property);
        if (v != null) {
            try {
                return Integer.parseInt(v.startsWith("#") ? v.substring(1) : v, 16) & 0xFFFFFF;
            } catch (NumberFormatException ignored) {
                // use the fallback
            }
        }
        return fallback;
    }

    private static int argb(int rgb, int alpha) {
        return (alpha << 24) | (rgb & 0xFFFFFF);
    }

    private static int mix(int a, int b, float t) {
        int r = (int) (((a >> 16) & 255) + ((((b >> 16) & 255) - ((a >> 16) & 255)) * t));
        int g = (int) (((a >> 8) & 255) + ((((b >> 8) & 255) - ((a >> 8) & 255)) * t));
        int bl = (int) ((a & 255) + (((b & 255) - (a & 255)) * t));
        return (r << 16) | (g << 8) | bl;
    }

    @Override
    protected void init() {
        // stars are made once per size so they do not flicker
        Random rng = new Random(7);
        int n = Math.max(60, this.width * this.height / 4000);
        starX = new int[n];
        starY = new int[n];
        starSize = new int[n];
        for (int i = 0; i < n; i++) {
            starX[i] = rng.nextInt(Math.max(1, this.width));
            starY[i] = rng.nextInt(Math.max(1, this.height * 3 / 4));
            starSize[i] = rng.nextInt(10) == 0 ? 2 : 1;
        }

        int w = 200;
        int x = this.width / 2 - w / 2;
        int y = this.height / 2 - 10;
        this.addRenderableWidget(Button.builder(Component.translatable("menu.singleplayer"),
                b -> this.minecraft.gui.setScreen(new SelectWorldScreen(this)))
                .bounds(x, y, w, 20).build());
        this.addRenderableWidget(Button.builder(Component.translatable("menu.multiplayer"),
                b -> this.minecraft.gui.setScreen(new JoinMultiplayerScreen(this)))
                .bounds(x, y + 24, w, 20).build());
        this.addRenderableWidget(Button.builder(Component.translatable("menu.options"),
                b -> this.minecraft.gui.setScreen(new OptionsScreen(this, this.minecraft.options)))
                .bounds(x, y + 56, 98, 20).build());
        this.addRenderableWidget(Button.builder(Component.translatable("menu.quit"),
                b -> this.minecraft.stop())
                .bounds(x + 102, y + 56, 98, 20).build());
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g, int mouseX, int mouseY, float delta) {
        int top = mix(BG, 0x000000, 0.45f);
        int low = mix(BG, ACCENT, 0.38f);
        g.fillGradient(0, 0, this.width, this.height, argb(top, 255), argb(low, 255));
        for (int i = 0; i < starX.length; i++) {
            g.fill(starX[i], starY[i], starX[i] + starSize[i], starY[i] + starSize[i], 0xCCFFFFFF);
        }
        // dark ground at the bottom
        int ground = this.height * 5 / 6;
        g.fillGradient(0, ground, this.width, this.height, argb(mix(BG, 0x000000, 0.6f), 255), argb(0x000000, 255));
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mouseX, int mouseY, float delta) {
        super.extractRenderState(g, mouseX, mouseY, delta); // background and buttons

        float scale = 6f;
        String logo = "NYX";
        int logoW = (int) (this.font.width(logo) * scale);
        int lx = this.width / 2 - logoW / 2;
        int ly = this.height / 2 - 100;
        g.pose().pushMatrix();
        g.pose().translate(lx, ly);
        g.pose().scale(scale, scale);
        g.text(this.font, logo, 0, 0, argb(ACCENT, 255), true);
        g.pose().popMatrix();

        String sub = "launched with Nyx";
        g.text(this.font, sub, this.width / 2 - this.font.width(sub) / 2, ly + (int) (9 * scale) + 6, 0xFFB8B4C8, true);
    }

    @Override
    public boolean shouldCloseOnEsc() {
        return false; // like the vanilla title screen
    }
}
