class InOsc
  def initialize
    @len = 1
  end

  def poke
    if @len
      clear
      @len & 7
    end
  end

  def loop_poke(n)
    if @len
      while n > 0
        @len & 7
        clear
        n -= 1
      end
    end
  end

  def clear
    @len = nil
  end
end
