class Banks
  def initialize(buf, empty)
    @banks = (0...2).map { buf.slice!(0, 2) }
    @chr = empty ? [0] * 2 : @banks.first.dup
    @last = @banks.last.dup
    @colors = [@banks[1][0]] * 3
    @name = @count = nil
  end

  def show
    p @banks, @chr, @last, @colors, @name, @count
    p @banks[0][0, 2] == [1, 2], @banks[0][5, 1] != [1]
  end
end

b = Banks.new([1, 2, 3, 4, 5], false)
b.show
