class Bus
  def initialize
    @ram = [1, 2, 3, 4]
    @peeks = {}
    @pokes = {}
    @count = 0
  end

  def peek_a(addr)
    addr + 100
  end

  def poke_a(addr, data)
    @count += data
  end

  def add(peek, poke)
    peek = @peeks[peek] ||= peek
    poke = @pokes[poke] ||= poke
    [peek, poke]
  end

  def run
    add(method(:peek_a), method(:poke_a))
    add(method(:peek_a), nil)
    add(@ram, method(:poke_a))
    add(@ram, nil)
    add([1, 2, 3, 4], nil)
    p @peeks.size
    p @pokes.size
    p @peeks.key?(method(:peek_a))
    p @peeks.key?([1, 2, 3, 4])
    p @peeks.key?([1, 2, 3])
    p @pokes.key?(nil)
  end
end

Bus.new.run
seen = {}
seen[[1, :a]] = 1
seen[[1, :a]] = 2
k = [5, 6]
long = {}
long[k] = 1
long[[5, 6]] = 2
long[[5]] = 3
p long.size
p long
p seen.size
p seen[[1, :a]]
