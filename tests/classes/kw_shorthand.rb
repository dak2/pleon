class KwShortBase
  def take(x:, y: 1)
    x * 2 + y
  end
end

class KwShort < KwShortBase
  attr_reader :n

  def initialize(n: 0)
    @n = n
  end

  def a
    puts "a"
    1
  end

  def b
    puts "b"
    2
  end

  def pair(a:, b:)
    a - b
  end

  def order
    pair(b:, a:)
  end

  def secret
    40
  end

  def via_method
    take(x: 1) + take(x: secret)
  end

  def take(x:, y: 1)
    super(x:) + super(x:, y:)
  end

  def build
    n = 7
    KwShort.new(n:)
  end

  def via_local
    secret = 2
    take(x: secret) + take(x:secret)
  end

  def through_block
    total = 0
    [1, 2].each do |v|
      total += take(x: v)
    end
    x = 10
    total + take(x:)
  end
end

k = KwShort.new
p k.order
p k.take(x: 3)
p k.build.n
p k.via_local
p k.through_block
h = {a: 1}
z = 5
p h.merge(z:)
p h.merge(z:, a: 2)
q = {z:}
p q
x = 3
p({x:, w: x + 1})
begin
  raise "boom"
rescue => e
  highlight = false
  puts e.full_message(highlight:)
end
