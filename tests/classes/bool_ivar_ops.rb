n = ARGV.size
class HaltFlags
  def initialize
    @halted = true
    @irq = false
    @n = 0
  end

  def tick(c)
    @n += 1
    @halted &= c > 1
    @irq |= c == 3
    @irq ^= @n == 2
    [@halted, @irq]
  end
end
cpu = HaltFlags.new
p cpu.tick(n + 3), cpu.tick(n + 1), cpu.tick(n + 3)
