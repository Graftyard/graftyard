export default {
  async scheduled(controller) {
    console.log(`cronprobe cron=${JSON.stringify(controller.cron)} at=${controller.scheduledTime}`);
  },
};
