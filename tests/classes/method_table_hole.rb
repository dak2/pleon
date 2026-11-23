class MhBus
  def initialize
    @fetch = [nil] * 3
    @fetch[1] = method(:peek)
  end

  def peek(addr)
    addr + 40
  end

  def read(addr)
    @fetch[addr][addr]
  end
end

bus = MhBus.new
puts bus.read(1)
begin
  bus.read(0)
rescue NoMethodError => e
  puts e.message
end
