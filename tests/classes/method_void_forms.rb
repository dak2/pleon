class Wire
  def initialize
    @ram = [0, 0, 0, 0]
    @w = method(:put)
    @list = [method(:put), @ram.method(:[]=)]
    @subs = []
  end

  def put(addr, data)
    p [addr, data]
    addr
  end

  def other(addr, data)
    p [:other, addr, data]
    data
  end

  def pick
    method(:put)
  end

  def add(w)
    @subs << w
  end

  def run
    add(method(:put))
    add((method(:other)))
    add(@ram.method(:[]=))
    add(@ram.size > 2 ? method(:put) : method(:other))
    add(@ram.size > 9 ? method(:put) : method(:other))
    @w.call(1, 2)
    @list.each { |f| f.call(2, 3) }
    @subs.each { |f| f.call(3, 4) }
    pick.call(5, 6)
    p @ram
  end
end

Wire.new.run
