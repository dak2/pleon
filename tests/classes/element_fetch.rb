class Cpu
  def initialize
    @ram = [10, 20, 30]
    @data = 0
    @lo = 0
    @hi = 0
    @op = nil
  end

  def load(addr, wide)
    @data = wide ? @ram[addr] : @ram[0]
    @data
  end

  def split(pair)
    @lo, @hi = pair
    @lo + @hi
  end

  def step(addr)
    @op = @ram[addr]
    case @op
    when 10 then "ten"
    when 20, 30 then "big"
    else "none"
    end
  end
end

c = Cpu.new
p c.load(2, true)
p c.load(5, false)
p c.split([3, 4])
p c.step(1)
p c.step(0)
p c.step(9)
counts = { 0 => 1 }
banks = [0, 1]
bank = banks[1]
counts[bank] ||= 5
p counts
