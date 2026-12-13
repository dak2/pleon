class Cartridge
  LOGO = [1, 2, 3, 4].freeze
  DUMP = %w[ce ed 66 66].map(&:hex).freeze

  def initialize(data)
    @data = data
  end

  def check
    logo = @data[0..3]
    logo == DUMP ? logo.size : 0
  end

  def head = LOGO[0..1]
  def hexes = LOGO[0..1].map { |x| x.to_s }
  def grow(n)
    b = LOGO[1..2]
    b << n
    b[0] = 100
    b
  end
end

c = Cartridge.new([206, 237, 102, 102])
p c.check, c.head, c.hexes
x = c.grow(ARGV.size + 5)
x << 7
p x, c.head.push(9), Cartridge::LOGO
