using System;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    // Submissions and Close run on the dispatcher. Completions may run on any thread.
    internal sealed class WindowLifetime
    {
        private readonly CancellationTokenSource _source = new CancellationTokenSource();
        private int _references = 1;
        internal readonly CancellationToken Token;
        internal WindowLifetime() { Token = _source.Token; }

        internal async Task<T> Run<T>(Func<Task<T>> start)
        {
            Token.ThrowIfCancellationRequested();
            Interlocked.Increment(ref _references);
            try { return await start().ConfigureAwait(false); }
            finally { Release(); }
        }

        internal Task Run(Func<Task> start)
        {
            return Run(async delegate { await start().ConfigureAwait(false); return true; });
        }

        internal void Close()
        {
            if (Token.IsCancellationRequested) return;
            try { _source.Cancel(); }
            finally { Release(); }
        }

        private void Release()
        {
            if (Interlocked.Decrement(ref _references) == 0) _source.Dispose();
        }
    }

    internal sealed class MenuOpeningSequence
    {
        private long _sequence;
        private bool _open;
        internal void Open() { _sequence++; _open = true; }
        internal void Close() { _open = false; }

        internal async Task ReadAsync<T>(Func<T> read, Action<T> apply)
        {
            long sequence = _sequence;
            T result = await Task.Run(read);
            if (_open && sequence == _sequence) apply(result);
        }
    }

    // Dispatcher-owned. Concurrent callers await the entire drain, including the requested follow-up.
    internal sealed class SessionRefreshQueue
    {
        private TaskCompletionSource<bool> _active;
        private bool _pending, _details, _closed;

        internal Task Request(Func<bool, Task> read, bool details)
        {
            if (_closed) return Task.FromResult(false);
            _pending = true;
            _details |= details;
            if (_active != null) return _active.Task;
            var completion = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
            _active = completion;
            Drain(read, completion);
            return completion.Task;
        }

        private async void Drain(Func<bool, Task> read, TaskCompletionSource<bool> completion)
        {
            try
            {
                while (_pending)
                {
                    bool details = _details;
                    _details = _pending = false;
                    await read(details);
                }
                completion.SetResult(true);
            }
            catch (OperationCanceledException) { completion.SetCanceled(); }
            catch (Exception ex) { completion.SetException(ex); }
            finally { _active = null; }
        }

        internal void Close() { _closed = true; _pending = _details = false; }
    }
}
