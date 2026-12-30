// The signed-in member comes from the shell's account; the screen only needs when the session ends.
export default {
  pages: ["access"],
  unavailable: null,
  can: [],
  async load(ctx, data) {
    const session = await ctx.client.session();
    data.session = { expiresAt: session.expires_at };
  },
  actions() {
    return {};
  },
};
