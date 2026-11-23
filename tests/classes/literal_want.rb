class Decoder
  def initialize
    @ops = [1, :nop]
    @slots = [2, 3]
    @flags = { size: 4, wide: true }
    @mode = { name: :fast }
  end

  def width(spec)
    case spec
    when Symbol then 1
    else spec.size
    end
  end

  def size_of(h)
    h.size
  end

  def run
    puts width([:lda, 0xa9])
    puts width([:nop, :nop, 2])
    puts width(:brk)
    x = 3
    puts width([:lda, x])
    puts size_of({ a: 1, b: true })
    puts @ops.size
    @slots << nil
    puts @slots.size
    puts @flags.size
  end
end

Decoder.new.run
